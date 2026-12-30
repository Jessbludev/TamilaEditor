#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Escaner de caracteres escondidos, cirilicos/homografias, mojibake y anomalias Unicode.

Salida estrictamente en UTF-8. Es la interfaz de un solo fichero que buscaba
el uso original; la deteccion vive en scanlib.py, que es la que usa tambien
kati_scan.py. Las diferencias respecto a la version previa:

* los ficheros binarios se detectan y se saltan en vez de decodificarse;
* hay un limite de tamano por fichero;
* los enlaces simbolicos no se siguen;
* los caminhos del informe son relativos;
* el saneado nunca modifica el fichero de origen (--clean escribe en stdout).
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from dataclasses import asdict

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from scanlib import (  # noqa: E402
    Policy,
    SCHEMA,
    decode_text,
    is_binary,
    sanitize_text,
    scan_emoji_tags,
    scan_text,
)


def main(argv=None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")

    parser = argparse.ArgumentParser(description="Escaner Unicode (salida UTF-8).")
    parser.add_argument("file", nargs="?", help="Ruta del archivo a escanear (si se omite, lee stdin).")
    parser.add_argument("--json", action="store_true", help="Salida JSON en UTF-8.")
    parser.add_argument("--clean", action="store_true", help="Imprime el texto saneado en UTF-8.")
    args = parser.parse_args(argv)

    policy = Policy()

    if args.file:
        with open(args.file, "rb") as fh:
            raw_bytes = fh.read()
        if len(raw_bytes) > policy.max_file_bytes:
            print("unicode_scanner: fichero por encima del limite (%d bytes)" % policy.max_file_bytes,
                  file=sys.stderr)
            return 2
        if is_binary(raw_bytes):
            print("unicode_scanner: %s es binario, no se escanea como texto" % args.file,
                  file=sys.stderr)
            return 2
        text, had_error = decode_text(raw_bytes)
        source = os.path.basename(args.file)
    else:
        raw_bytes = sys.stdin.buffer.read()
        text, had_error = decode_text(raw_bytes)
        source = "stdin"

    findings = scan_text(text, source, policy)
    findings.extend(scan_emoji_tags(text, source))
    findings.sort(key=lambda f: (f.line, f.column, f.kind))

    if args.clean:
        sys.stdout.buffer.write(sanitize_text(text, source, policy).encode("utf-8"))
        return 0

    if args.json:
        payload = {
            "schema": SCHEMA,
            "encoding": "UTF-8",
            "total_findings": len(findings),
            "findings": [asdict(f) for f in findings],
        }
        out = json.dumps(payload, ensure_ascii=False, indent=2) + "\n"
        sys.stdout.buffer.write(out.encode("utf-8"))
    else:
        lines = ["ENCODING: UTF-8 | FINDINGS: %d" % len(findings)]
        for f in findings:
            lines.append("L%d:C%d [%s/%s] %s (%s) - %s" % (
                f.line, f.column, f.severity, f.kind, f.codepoint, f.sample, f.detail))
        sys.stdout.buffer.write(("\n".join(lines) + "\n").encode("utf-8"))

    return 1 if findings else 0


if __name__ == "__main__":
    raise SystemExit(main())
