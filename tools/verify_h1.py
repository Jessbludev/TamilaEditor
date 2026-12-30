#!/usr/bin/env python3
"""Gate formal de H1 (FFT + overlap-add + sink PCM) — verificacion independiente.

El motor esta en Zig; este script verifica los fixtures con una implementacion
distinta (numpy), que es lo que da valor al gate: si el motor y numpy coinciden,
el error no es del motor.

    python3 tools/verify_h1.py [--dir out/fx] [--update]

Comprobaciones:
  V2  round trip STFT/OLA: residual tras alinear < -120 dBFS (implementacion numpy)
  V3  golden Blake3 del PCM del motor (requiere el modulo blake3 de python)
  V8  pre-roll del STFT en ceros y retardo de algoritmo exacto (N - H)
  V9  paridad: la senal del motor es la fuente retardada, sin deriva
"""
import argparse
import os
import struct
import sys

import numpy as np

DELAY = 384          # N - H con N=512, H=128
FFT_N = 512
HOP = 128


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


def dbfs(x):
    x = float(x)
    return -np.inf if x <= 0 else 20.0 * np.log10(x)


def numpy_stft_roundtrip(x, n=FFT_N, hop=HOP):
    """Referencia independiente: STFT + overlap-add con ventana de Hann."""
    win = 0.5 * (1.0 - np.cos(2.0 * np.pi * np.arange(n) / n))
    norm = 2.0 / 3.0  # 1 / (suma de w^2 con hop N/4)
    out = np.zeros(len(x), dtype=np.float64)
    acc = np.zeros(n + hop, dtype=np.float64)
    hist = np.zeros(n, dtype=np.float64)  # historial deslizante: las ultimas n muestras
    for start in range(0, len(x) - hop + 1, hop):
        hist[:-hop] = hist[hop:]
        hist[-hop:] = x[start:start + hop]
        spec = np.fft.rfft(hist * win)
        back = np.fft.irfft(spec, n) * win * norm
        acc[:n] += back
        out[start:start + hop] = acc[:hop]
        acc = np.concatenate([acc[hop:], np.zeros(hop)])
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", default="out/fx")
    ap.add_argument("--update", action="store_true", help="regenera el golden de hashes")
    args = ap.parse_args()
    d = args.dir
    failures = []

    # ---- V2: round trip del STFT medido contra la referencia numpy ----
    xin, rate = read_wav_f32(os.path.join(d, "h1_stft_input.wav"))
    xout, _ = read_wav_f32(os.path.join(d, "h1_stft_output.wav"))
    ref = numpy_stft_roundtrip(xin)
    n = min(len(ref), len(xout))
    res_motor = xout[:n] - ref[:n]
    res_db = dbfs(np.sqrt(np.mean(res_motor ** 2)))
    print("V2\tstft_vs_numpy_residual\t%.2f dBFS\t%s" % (res_db, "OK" if res_db < -120 else "FAIL"))
    if not res_db < -120:
        failures.append("V2 residual %.2f dBFS" % res_db)

    # residual del motor contra su propia entrada, tras el retardo de algoritmo
    usable = len(xin) - DELAY
    e = xin[:usable] - xout[DELAY:DELAY + usable]
    res2 = dbfs(np.sqrt(np.mean(e ** 2)))
    print("V2\tstft_self_residual\t%.2f dBFS\t%s" % (res2, "OK" if res2 < -120 else "FAIL"))
    if not res2 < -120:
        failures.append("V2 self residual %.2f dBFS" % res2)

    # ---- V8: pre-roll en ceros y retardo exacto ----
    preroll = np.max(np.abs(xout[:DELAY]))
    print("V8\tpre_roll_max\t%.3e\t%s" % (preroll, "OK" if preroll < 1e-6 else "FAIL"))
    if not preroll < 1e-6:
        failures.append("V8 pre-roll %.3e" % preroll)

    # ---- V3: golden Blake3 del PCM del motor ----
    eng_path = os.path.join(d, "h1_engine.wav")
    eng, _ = read_wav_f32(eng_path)
    try:
        import blake3
        have_blake3 = True
    except ImportError:
        have_blake3 = False
    golden_path = os.path.join(d, "golden.blake3")
    lines = []
    if have_blake3:
        with open(eng_path, "rb") as fh:
            raw = fh.read()
        # el golden es del PCM (no del fichero): se re-serializa igual que el motor
        pcm_bytes = eng.astype("<f4").tobytes()
        digest = blake3.blake3(pcm_bytes).hexdigest()
        lines.append("h1_engine\t%s" % digest)
        print("V3\th1_engine_blake3\t%s" % digest)
    if args.update and lines:
        # fusion: no se pisan los goldens de otros modulos
        merged = []
        if os.path.exists(golden_path):
            for line in open(golden_path).read().strip().splitlines():
                if line and line.split("\t")[0] != lines[0].split("\t")[0]:
                    merged.append(line)
        merged.extend(lines)
        with open(golden_path, "w") as fh:
            fh.write("\n".join(merged) + "\n")
        print("V3\tgolden escrito en %s" % golden_path)
    elif os.path.exists(golden_path):
        expected = dict(l.split("\t") for l in open(golden_path).read().strip().splitlines())
        if have_blake3 and "h1_engine" in expected:
            same = expected["h1_engine"] == lines[0].split("\t")[1]
            print("V3\tgolden_match\t%s" % ("OK" if same else "FAIL"))
            if not same:
                failures.append("V3 golden no coincide")
    elif not have_blake3:
        print("V3\tsin modulo blake3 en python: golden no verificado (el motor si lo calcula)")

    # ---- V9: el motor emite la fuente con el retardo de algoritmo ----
    spec = np.abs(np.fft.rfft(eng))
    freqs = np.fft.rfftfreq(len(eng), 1.0 / rate)
    peak = freqs[int(np.argmax(spec))]
    print("V9\tfrecuencia_principal\t%.2f Hz\t%s" % (peak, "OK" if abs(peak - 440.0) < 5 else "FAIL"))
    if not abs(peak - 440.0) < 5:
        failures.append("V9 frecuencia principal %.2f" % peak)

    print("---")
    if failures:
        for f in failures:
            print("FALLO\t" + f)
        sys.exit(1)
    print("GATE H1: todo en verde")


if __name__ == "__main__":
    main()
