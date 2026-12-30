#!/usr/bin/env python3
"""Gate formal de H2 (grafo + SPSC + automatizacion sample-accurate).

Verificacion independiente del motor: el criterio de H2 es que un evento con
timestamp cae en la MUESTRA EXACTA. Aqui se comprueba sobre el WAV del runtime,
sin consultar el motor.

    python3 tools/verify_h2.py [--dir out/fx] [--update]

Comprobaciones:
  H2a  el escalon de ganancia empieza en la muestra exacta (frame 24000)
  H2b  antes del escalon la salida es silencio exacto
  H2c  golden Blake3 del PCM del runtime (implementacion python contra Zig)
"""
import argparse
import os
import struct
import sys

import numpy as np

STEP_FRAME = 24000
THRESHOLD = 0.05


def read_wav_f32(path):
    with open(path, "rb") as fh:
        data = fh.read()
    if data[0:4] != b"RIFF" or data[8:12] != b"WAVE":
        raise SystemExit("no es un WAV: " + path)
    pos, fmt, payload = 12, None, None
    while pos + 8 <= len(data):
        cid = data[pos:pos + 4]
        size = struct.unpack("<I", data[pos + 4:pos + 8])[0]
        body = pos + 8
        if cid == b"fmt ":
            fmt = struct.unpack("<HHIIHH", data[body:body + 16])
        elif cid == b"data":
            payload = data[body:body + size]
        pos = body + size + (size % 2)
    if fmt is None or payload is None:
        raise SystemExit("WAV sin fmt/data: " + path)
    audio_format, channels, rate, _, _, bits = fmt
    if audio_format != 3 or bits != 32:
        raise SystemExit("se espera WAV float32 mono")
    samples = np.frombuffer(payload, dtype="<f4").astype(np.float64)
    if channels > 1:
        samples = samples.reshape(-1, channels).mean(axis=1)
    return samples, rate


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", default="out/fx")
    ap.add_argument("--update", action="store_true")
    args = ap.parse_args()
    path = os.path.join(args.dir, "h2_runtime.wav")
    x, rate = read_wav_f32(path)
    failures = []

    # H2a: la primera muestra con senal debe ser exactamente STEP_FRAME
    nz = np.nonzero(np.abs(x) > THRESHOLD)[0]
    first = int(nz[0]) if len(nz) else -1
    ok = first == STEP_FRAME
    print("H2a\tprimera_muestra_con_senal\t%d\tesperada=%d\t%s" % (first, STEP_FRAME, "OK" if ok else "FAIL"))
    if not ok:
        failures.append("H2a primera muestra %d != %d" % (first, STEP_FRAME))

    # H2b: antes del escalon, silencio exacto
    pre = float(np.max(np.abs(x[:STEP_FRAME]))) if STEP_FRAME <= len(x) else 1.0
    print("H2b\tmax_antes_del_escalon\t%.3e\t%s" % (pre, "OK" if pre == 0.0 else "FAIL"))
    if pre != 0.0:
        failures.append("H2b no hay silencio exacto antes del escalon (%.3e)" % pre)

    # H2c: golden Blake3 (python) contra el golden generado por Zig
    try:
        import blake3
    except ImportError:
        print("H2c\tsin modulo blake3 en python: golden no verificado")
        blake3 = None
    if blake3 is not None:
        digest = blake3.blake3(x.astype("<f4").tobytes()).hexdigest()
        print("H2c\th2_runtime_blake3\t%s" % digest)
        golden_path = os.path.join(args.dir, "golden.blake3")
        line = "h2_runtime\t%s" % digest
        if args.update:
            with open(golden_path, "a") as fh:
                fh.write(line + "\n")
            print("H2c\tgolden anadido a %s" % golden_path)
        elif os.path.exists(golden_path):
            expected = dict(l.split("\t") for l in open(golden_path).read().strip().splitlines())
            if "h2_runtime" in expected:
                same = expected["h2_runtime"] == digest
                print("H2c\tgolden_match\t%s" % ("OK" if same else "FAIL"))
                if not same:
                    failures.append("H2c golden no coincide")

    print("---")
    if failures:
        for f in failures:
            print("FALLO\t" + f)
        sys.exit(1)
    print("GATE H2: todo en verde")


if __name__ == "__main__":
    main()
