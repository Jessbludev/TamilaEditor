#!/usr/bin/env python3
"""Tests del pipeline gen (referencia). Ejecutar: python3 run_tests.py"""
import json, struct, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
failed = 0

def check(name, cond, detail=""):
    global failed
    if cond:
        print(f"  PASS  {name}" + (f"  ({detail})" if detail else ""))
    else:
        print(f"  FAIL  {name}" + (f"  ({detail})" if detail else ""))
        failed += 1

def main():
    print("=== gen_demo tests ===")
    for name in ("albedo.png", "normal.png", "terrain.obj", "terrain.glb", "REPORT.json"):
        p = ROOT / name
        check(f"exists {name}", p.is_file(), f"{p.stat().st_size} B" if p.is_file() else "missing")

    glb = (ROOT / "terrain.glb").read_bytes()
    check("glb magic", glb[:4] == b"glTF")
    ver, length = struct.unpack_from("<II", glb, 4)
    check("glb version 2", ver == 2)
    check("glb length matches", length == len(glb), f"{length} vs {len(glb)}")

    jlen, jtype = struct.unpack_from("<II", glb, 12)
    check("json chunk type", jtype == 0x4E4F534A)
    doc = json.loads(glb[20:20+jlen].rstrip(b" "))
    attrs = doc["meshes"][0]["primitives"][0]["attributes"]
    for a in ("POSITION", "NORMAL", "TEXCOORD_0", "COLOR_0"):
        check(f"accessor {a}", a in attrs)

    report = json.loads((ROOT / "REPORT.json").read_text())
    check("report has files", "files" in report)
    print()
    if failed:
        print(f"{failed} FAILED")
        sys.exit(1)
    print("All PASSED")

if __name__ == "__main__":
    main()
