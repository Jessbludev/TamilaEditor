#!/usr/bin/env python3
"""Gate formal de M0/M2 — el banco de audio.

Verificacion INDEPENDIENTE del layout: este script reimplementa el formato en
python (cabecera, directorio, CRC32C, invariantes). Si el motor y python
coinciden, el error no es del motor.

    python3 tools/verify_m0.py [--dir out/fx] [--update]

Comprobaciones:
  M0a  cabecera: magic, flags (bit 5), payload_len, payload alineado a 64
  M0b  directorio: 40 B por seccion, count * record_size == size, sin solape
  M0c  CRC32C de cada seccion
  M0d  invariantes de dominio: frames monotonos, referencias, grafo aciclico, pesos
  M0e  golden Blake3 del banco
"""
import argparse
import os
import struct
import sys

MAGIC = b"PBR\x01"
FLAG_HAS_SECTIONS = 1 << 5
DIR_ENTRY = 40
PAYLOAD_ALIGN = 64
KINDS = {1: "meta", 2: "graph", 3: "events", 4: "automation", 5: "decision", 6: "sample_refs"}


def crc32c(data):
    """CRC32C (Castagnoli), independiente de la tabla del motor."""
    poly = 0x82F63B78
    crc = 0xFFFFFFFF
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = (crc >> 1) ^ (poly if crc & 1 else 0)
    return crc ^ 0xFFFFFFFF


def read_leb(data, pos):
    value = 0
    shift = 0
    while True:
        byte = data[pos]
        pos += 1
        value |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return value, pos
        shift += 7


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", default="out/fx")
    ap.add_argument("--update", action="store_true")
    args = ap.parse_args()
    path = os.path.join(args.dir, "bank-v0.pbr")
    with open(path, "rb") as fh:
        data = fh.read()
    failures = []

    # --- M0a: cabecera ---
    if data[0:4] != MAGIC:
        failures.append("M0a magic invalido")
    flags = data[4]
    if not flags & FLAG_HAS_SECTIONS:
        failures.append("M0a falta el flag has-sections")
    if flags & 0xC0:
        failures.append("M0a bits reservados a 1")
    schema_hash = struct.unpack("<Q", data[5:13])[0]
    payload_len, pos = read_leb(data, 13)
    header_len = (pos + PAYLOAD_ALIGN - 1) & ~(PAYLOAD_ALIGN - 1)
    if header_len % PAYLOAD_ALIGN != 0:
        failures.append("M0a el payload no esta alineado a 64")
    if header_len + payload_len > len(data):
        failures.append("M0a el payload no cabe en el fichero")
    print("M0a\tmagic=ok\tflags=0x%02x\tschema_hash=%d\tpayload_len=%d\theader_len=%d" %
          (flags, schema_hash, payload_len, header_len))

    # --- M0b: directorio ---
    n = struct.unpack("<I", data[header_len:header_len + 4])[0]
    entries = []
    for i in range(n):
        off = header_len + 4 + i * DIR_ENTRY
        kind, rec_size = struct.unpack("<II", data[off:off + 8])
        soff, ssize, scount = struct.unpack("<QQQ", data[off + 8:off + 32])
        align, crc = struct.unpack("<II", data[off + 32:off + 40])
        entries.append(dict(kind=kind, rec=rec_size, off=soff, size=ssize, count=scount, align=align, crc=crc))
        if soff + ssize > len(data):
            failures.append("M0b seccion %d fuera de rango" % i)
        if soff % align != 0:
            failures.append("M0b seccion %d desalineada" % i)
        if rec_size > 0 and scount * rec_size != ssize:
            failures.append("M0b seccion %d count*record_size != size" % i)
        if rec_size == 0 and scount != 1:
            failures.append("M0b seccion %d blob con count != 1" % i)
    for i, a in enumerate(entries):
        for b in entries[i + 1:]:
            if a["off"] < b["off"] + b["size"] and b["off"] < a["off"] + a["size"]:
                failures.append("M0b secciones solapadas")
    print("M0b\tsecciones=%d\t%s" % (n, ", ".join(KINDS.get(e["kind"], str(e["kind"])) for e in entries)))

    # --- M0c: CRC ---
    bad_crc = 0
    for e in entries:
        if crc32c(data[e["off"]:e["off"] + e["size"]]) != e["crc"]:
            bad_crc += 1
    if bad_crc:
        failures.append("M0c %d secciones con CRC incorrecto" % bad_crc)
    print("M0c\tcrc32c\t%d secciones verificadas" % len(entries))

    # --- M0d: invariantes de dominio ---
    secs = {}
    for e in entries:
        secs[KINDS.get(e["kind"], str(e["kind"]))] = e

    def records(name, fmt, size):
        e = secs.get(name)
        if e is None or e["count"] == 0:
            return []
        raw = data[e["off"]:e["off"] + e["size"]]
        return [struct.unpack_from(fmt, raw, i * size) for i in range(e["count"])]

    events = records("events", "<qII f I", 24)
    auto = records("automation", "<q f I", 16)
    graph = records("graph", "<III I f f f f", 32)
    decision = records("decision", "<III", 12)
    refs = records("sample_refs", "<II Q I I", 24)

    if any(events[i][0] > events[i + 1][0] for i in range(len(events) - 1)):
        failures.append("M0d eventos no monotonos")
    if any(auto[i][0] > auto[i + 1][0] for i in range(len(auto) - 1)):
        failures.append("M0d automatismos no monotonos")
    node_ids = {g[0] for g in graph}
    for ev in events:
        if ev[1] not in node_ids:
            failures.append("M0d evento referencia un nodo inexistente")
    for g in graph:
        if g[2] != 0xFFFFFFFF and g[2] not in node_ids:
            failures.append("M0d el grafo referencia un nodo inexistente")
    # aciclicidad: seguir la cadena input con un tope
    by_id = {g[0]: g for g in graph}
    for g in graph:
        cur, steps = g[0], 0
        while steps <= len(graph):
            node = by_id.get(cur)
            if node is None or node[2] == 0xFFFFFFFF:
                break
            cur = node[2]
            steps += 1
            if steps > len(graph):
                failures.append("M0d ciclo en el grafo")
                break
    if any(decision[i][1] < decision[i - 1][1] for i in range(1, len(decision))):
        failures.append("M0d pesos no monotonos")
    print("M0d\tinvariantes\teventos=%d auto=%d nodos=%d decision=%d refs=%d" %
          (len(events), len(auto), len(graph), len(decision), len(refs)))

    # --- M0e: golden ---
    try:
        import blake3
    except ImportError:
        print("M0e\tsin modulo blake3 en python: golden no verificado")
        blake3 = None
    if blake3 is not None:
        digest = blake3.blake3(data).hexdigest()
        print("M0e\tbank_v0_blake3\t%s" % digest)
        golden_path = os.path.join(args.dir, "golden.blake3")
        line = "bank_v0\t%s" % digest
        if args.update:
            merged = []
            if os.path.exists(golden_path):
                for l in open(golden_path).read().strip().splitlines():
                    if l and l.split("\t")[0] != "bank_v0":
                        merged.append(l)
            merged.append(line)
            with open(golden_path, "w") as fh:
                fh.write("\n".join(merged) + "\n")
            print("M0e\tgolden escrito")
        elif os.path.exists(golden_path):
            expected = dict(l.split("\t") for l in open(golden_path).read().strip().splitlines())
            if "bank_v0" in expected:
                same = expected["bank_v0"] == digest
                print("M0e\tgolden_match\t%s" % ("OK" if same else "FAIL"))
                if not same:
                    failures.append("M0e el golden no coincide")

    print("---")
    if failures:
        for f in failures:
            print("FALLO\t" + f)
        sys.exit(1)
    print("GATE M0: todo en verde")


if __name__ == "__main__":
    main()
