#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Escaner Unicode + emojis + metadata + chequeo estadistico LSB/entropia RGBA en PNG.

Salida estrictamente en UTF-8. Es la variante con estadistica RGBA; la
deteccion vive en scanlib.py.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from dataclasses import asdict

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from scanlib import (  # noqa: E402
    Finding,
    Policy,
    SCHEMA,
    SEVERITY_WARN,
    decode_text,
    is_binary,
    scan_emoji_tags,
    scan_png_bytes,
    scan_text,
)

IMAGE_SUFFIXES = {".png", ".jpg", ".jpeg", ".webp", ".svg"}


def scan_image(path: str, policy: Policy) -> tuple[list, dict]:
    findings = []
    stats = {}
    try:
        with open(path, "rb") as fh:
            data = fh.read()
    except OSError:
        return findings, stats
    if len(data) > policy.max_file_bytes:
        return findings, stats
    ext = os.path.splitext(path)[1].lower()
    if ext == ".png":
        findings, stats = scan_png_bytes(path, data, policy)
    elif ext == ".svg":
        text, _ = decode_text(data)
        findings.extend(scan_text(text, path, policy))
        low = text.lower()
        for block in ("<metadata", "<desc", "<script"):
            if block in low:
                findings.append(Finding(path=path, kind="SVG_EMBEDDED_BLOCK",
                                        severity=SEVERITY_WARN, codepoint="SVG",
                                        sample=block, detail="bloque embebido en SVG"))
    else:
        for marker in (b"Exif\x00\x00", b"http://ns.adobe.com/xap/1.0/", b"iTXt", b"tEXt"):
            if marker in data:
                findings.append(Finding(path=path, kind="IMAGE_METADATA_MARKER",
                                        severity=SEVERITY_WARN, codepoint=ext,
                                        sample=marker.decode("latin1", errors="replace"),
                                        detail="metadata presente"))
    return findings, stats


def main(argv=None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")

    parser = argparse.ArgumentParser(
        description="Escaner Unicode + emojis + metadata + RGBA LSB/entropia (salida UTF-8).")
    parser.add_argument("target", nargs="?", help="Archivo de texto o imagen (si se omite, lee stdin).")
    parser.add_argument("--scan-images", type=str, help="Directorio de emojis/imagenes para inspeccionar.")
    parser.add_argument("--rgba-stats", action="store_true", help="Incluye metricas RGBA por archivo PNG.")
    parser.add_argument("--json", action="store_true", help="Salida JSON en UTF-8.")
    args = parser.parse_args(argv)

    policy = Policy()
    policy.lsb_statistics = True
    findings = []
    rgba_stats = {}

    def process_image(path: str) -> None:
        f, st = scan_image(path, policy)
        findings.extend(f)
        if st:
            rgba_stats[path] = st

    if args.target:
        if os.path.splitext(args.target)[1].lower() in IMAGE_SUFFIXES:
            process_image(args.target)
        else:
            with open(args.target, "rb") as fh:
                data = fh.read()
            if is_binary(data):
                print("unicode_scann_img: %s es binario" % args.target, file=sys.stderr)
                return 2
            text, _ = decode_text(data)
            findings.extend(scan_text(text, args.target, policy))
            findings.extend(scan_emoji_tags(text, args.target))
    elif not args.scan_images:
        text, _ = decode_text(sys.stdin.buffer.read())
        findings.extend(scan_text(text, "stdin", policy))
        findings.extend(scan_emoji_tags(text, "stdin"))

    if args.scan_images and os.path.isdir(args.scan_images):
        for dirpath, dirnames, filenames in os.walk(args.scan_images):
            dirnames.sort()
            for name in sorted(filenames):
                if os.path.splitext(name)[1].lower() in IMAGE_SUFFIXES:
                    process_image(os.path.join(dirpath, name))

    findings.sort(key=lambda f: (f.path, f.line, f.column, f.kind))

    if args.json:
        payload = {"schema": SCHEMA, "encoding": "UTF-8",
                   "total_findings": len(findings),
                   "findings": [asdict(f) if hasattr(f, "__dataclass_fields__") else f.to_dict()
                                for f in findings]}
        if args.rgba_stats:
            payload["rgba_stats"] = rgba_stats
        out = json.dumps(payload, ensure_ascii=False, indent=2) + "\n"
        sys.stdout.buffer.write(out.encode("utf-8"))
    else:
        lines = ["ENCODING: UTF-8 | FINDINGS: %d" % len(findings)]
        for f in findings:
            lines.append("%s:L%d:C%d [%s/%s] %s %s - %s" % (
                f.path, f.line, f.column, f.severity, f.kind, f.codepoint, f.sample, f.detail))
        if args.rgba_stats and rgba_stats:
            lines.append("--- RGBA STATS (UTF-8) ---")
            for src, ch_map in rgba_stats.items():
                summary = ", ".join("%s=%s" % (ch, m) for ch, m in ch_map.items())
                lines.append("%s: %s" % (src, summary))
        sys.stdout.buffer.write(("\n".join(lines) + "\n").encode("utf-8"))

    return 1 if findings else 0


if __name__ == "__main__":
    raise SystemExit(main())
