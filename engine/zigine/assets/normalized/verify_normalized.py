#!/usr/bin/env python3
"""
Verification suite for the normalized glTF assets.
Every check prints NUMBERS, never a bare "OK".

Usage: python3 verify_normalized.py
"""
import base64
import json
import os

SRC = "/workspace/tools/models2"
DST = "/workspace/zigine/assets/normalized"

VALID_MAG = {9728: "NEAREST", 9729: "LINEAR"}
VALID_MIN = {9728, 9729, 9984, 9985, 9986, 9987}

ASSETS = [
    ("Ariana_model", "Ariana_model.gltf", "Ariana_model.bin"),
    ("Leticia_model", "Leticia_model.gltf", "Leticia_model.bin"),
    ("chica_estudiante", "21.gltf", "21.bin"),
]

COUNTS = ("accessors", "bufferViews", "meshes", "materials",
          "textures", "images", "nodes", "samplers", "scenes", "skins")

failures = []


def check(cond, label, detail=""):
    print(f"  [{'PASS' if cond else 'FAIL'}] {label}" + (f" -> {detail}" if detail else ""))
    if not cond:
        failures.append(label)
    return cond


for name, gltf, binf in ASSETS:
    op = os.path.join(SRC, name, gltf)
    np_ = os.path.join(DST, name, gltf)
    print("=" * 72)
    print(f"{name}/{gltf}")
    print("=" * 72)

    raw_o = open(op, encoding="utf-8").read()
    raw_n = open(np_, encoding="utf-8").read()

    # 1. JSON parses
    try:
        o = json.loads(raw_o)
        n = json.loads(raw_n)
        check(True, "JSON parses", f"{len(raw_o)} B orig / {len(raw_n)} B norm")
    except Exception as e:
        check(False, "JSON parses", str(e))
        continue

    # 2. structural counts identical
    bad = {k: (len(o.get(k, [])), len(n.get(k, [])))
           for k in COUNTS if len(o.get(k, [])) != len(n.get(k, []))}
    check(not bad, "counts identical", " ".join(
        f"{k}={len(n.get(k, []))}" for k in COUNTS) or "none")
    if bad:
        print(f"        MISMATCH: {bad}")

    # 3. base64 payload lengths identical (data URIs) + image byteLengths
    du_o = [im for im in o.get("images", []) if str(im.get("uri", "")).startswith("data:")]
    du_n = [im for im in n.get("images", []) if str(im.get("uri", "")).startswith("data:")]
    lens_o = [len(im["uri"]) for im in du_o]
    lens_n = [len(im["uri"]) for im in du_n]
    dec_o = [len(base64.b64decode(u["uri"].split(",", 1)[1])) for u in du_o]
    dec_n = [len(base64.b64decode(u["uri"].split(",", 1)[1])) for u in du_n]
    check(lens_o == lens_n,
          "data-URI base64 string lengths identical",
          f"{len(lens_n)} URIs, min={min(lens_n) if lens_n else '-'} "
          f"max={max(lens_n) if lens_n else '-'} total={sum(lens_n)}")
    check(dec_o == dec_n, "decoded image byte counts identical",
          f"total={sum(dec_n)} B decoded")
    check([u["uri"] for u in du_o] == [u["uri"] for u in du_n],
          "data-URI payloads bit-identical")

    # bufferView-backed images: byteLength preserved
    if not du_n:
        iml_o = [o["bufferViews"][im["bufferView"]]["byteLength"] for im in o["images"]]
        iml_n = [n["bufferViews"][im["bufferView"]]["byteLength"] for im in n["images"]]
        check(iml_o == iml_n, "image bufferView byteLengths identical",
              f"{len(iml_n)} images, total={sum(iml_n)} B")

    # 4. every sampler valid per spec
    bad_s = []
    for i, s in enumerate(n.get("samplers", [])):
        if "magFilter" not in s or "minFilter" not in s:
            bad_s.append(f"[{i}] missing filter")
        elif s["magFilter"] not in VALID_MAG or s["minFilter"] not in VALID_MIN:
            bad_s.append(f"[{i}] invalid enum")
    mag = {}
    mnf = {}
    for s in n.get("samplers", []):
        mag[s.get("magFilter")] = mag.get(s.get("magFilter"), 0) + 1
        mnf[s.get("minFilter")] = mnf.get(s.get("minFilter"), 0) + 1
    check(not bad_s, "all samplers have valid magFilter+minFilter",
          f"{len(n.get('samplers', []))} samplers; "
          f"magFilter={ {k: VALID_MAG[k] for k in mag if k in VALID_MAG} } "
          f"minFilter={ {k: VALID_MIN.__class__ and k for k in mnf} }"
          if False else
          f"{len(n.get('samplers', []))} samplers; mag={mag} min={mnf}")
    if bad_s:
        for b in bad_s[:10]:
            print(f"        {b}")

    # 5. every image has a mimeType
    bad_m = [i for i, im in enumerate(n.get("images", []))
             if "mimeType" not in im and not str(im.get("uri", "")).startswith("data:")]
    check(not bad_m, "all images declare mimeType",
          f"{len(n.get('images', []))} images; "
          f"mimeTypes={ {im.get('mimeType') for im in n['images']} }")

    # 6. bufferViews inside the .bin, ranges fit
    binp = os.path.join(DST, name, binf)
    size = os.path.getsize(binp)
    declared = n["buffers"][0]["byteLength"]
    oob = [i for i, v in enumerate(n["bufferViews"])
           if v.get("byteOffset", 0) + v["byteLength"] > size]
    check(not oob, "all bufferViews fit inside .bin",
          f"{len(n['bufferViews'])} bufferViews, bin={size} B, "
          f"declared byteLength={declared} (match={declared == size}), "
          f"max end={max((v.get('byteOffset', 0) + v['byteLength']) for v in n['bufferViews'])}, "
          f"OOB={len(oob)}")

    # 7. buffer uri resolves on disk
    bufs = n["buffers"]
    miss = [b.get("uri") for b in bufs
            if b.get("uri") and not b["uri"].startswith("data:")
            and not os.path.exists(os.path.join(DST, name, b["uri"]))]
    check(not miss, "buffer uris resolve on disk",
          f"uris={[b.get('uri') for b in bufs]} missing={miss}")

    # 8. mimeType matches actual decoded/embedded bytes
    mism = 0
    if du_n:
        data = open(binp, "rb").read()
        for im in n["images"]:
            payload = base64.b64decode(im["uri"].split(",", 1)[1])
            act = ("image/png" if payload.startswith(b"\x89PNG\r\n\x1a\n")
                   else "image/jpeg" if payload.startswith(b"\xff\xd8\xff") else "?")
            if act != im["mimeType"]:
                mism += 1
    else:
        data = open(binp, "rb").read()
        for im in n["images"]:
            v = n["bufferViews"][im["bufferView"]]
            payload = data[v.get("byteOffset", 0):v.get("byteOffset", 0) + v["byteLength"]]
            act = ("image/png" if payload.startswith(b"\x89PNG\r\n\x1a\n")
                   else "image/jpeg" if payload.startswith(b"\xff\xd8\xff") else "?")
            if act != im["mimeType"]:
                mism += 1
    check(mism == 0, "declared mimeType matches real bytes", f"mismatches={mism}")

    # 9. byte-level: how much of the file changed?
    if raw_o == raw_n:
        print(f"  [PASS] file byte-identical to source (0 bytes changed)")
    else:
        ol, nl = raw_o.split("\n"), raw_n.split("\n")
        same = sum(1 for a, b in zip(ol, nl) if a == b)
        print(f"  [INFO] bytes: {len(raw_o)} -> {len(raw_n)} (delta {len(raw_n)-len(raw_o):+d}); "
              f"lines: {len(ol)} -> {len(nl)}; unchanged lines {same}/{len(nl)}")

    # 10. .bin untouched
    bsrc = os.path.join(SRC, name, binf)
    same_bin = open(bsrc, "rb").read() == open(binp, "rb").read()
    check(same_bin, ".bin binary byte-identical to source", f"{size} B")
    print()

print("=" * 72)
print(f"TOTAL FAILURES: {len(failures)}")
for f in failures:
    print(f"  - {f}")
print("=" * 72)