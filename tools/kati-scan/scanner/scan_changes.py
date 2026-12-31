#!/usr/bin/env python3
"""Escanea solo las líneas añadidas entre dos commits (caracteres ocultos).

Reutiliza las reglas de scanlib.py y la política del repositorio. El coste es
proporcional al diff, no al tamaño del proyecto.

    python3 tools/kati-scan/scanner/scan_changes.py BASE [HEAD]

Salida: 0 limpio, 1 hallazgos bloqueantes, 2 error.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from kati_scan import load_policy  # noqa: E402
from scanlib import SEVERITY_BLOCK, Finding, scan_emoji_tags, scan_text  # noqa: E402

POLICY = "platform/policy/scan-policy.json"
HUNK = re.compile(rb"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@")
# str.splitlines() consume estos separadores y scan_text no llegaría a verlos.
SEPARATORS = ("\u2028", "\u2029", "\x0b", "\x0c", "\x1c", "\x1d", "\x1e", "\x85")


def git(*args: str) -> bytes:
    command = ["git", "-c", "core.quotePath=false", *args]
    return subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout


def scan_line(path: str, number: int, raw: bytes, policy) -> list:
    try:
        text = raw.rstrip(b"\r").decode("utf-8")
    except UnicodeDecodeError:
        return [Finding(path, number, 1, "invalid_utf8", SEVERITY_BLOCK)]
    if number == 1:
        text = text.removeprefix("\ufeff")
    found = [
        Finding(path, number, text.index(ch) + 1, "line_separator", SEVERITY_BLOCK, "U+%04X" % ord(ch))
        for ch in SEPARATORS
        if ch in text
    ]
    for finding in scan_text(text, path, policy) + scan_emoji_tags(text, path):
        finding.line = number
        found.append(finding)
    return found


def scan(base: str, head: str, policy) -> list:
    changed = git("diff", "--name-only", "-z", "--diff-filter=AMR", base, head)
    findings = []
    for path in filter(None, changed.decode("utf-8", "surrogateescape").split("\0")):
        extension = os.path.splitext(path)[1].lower()
        if policy.is_excluded(path) or extension in policy.binary_extensions:
            continue
        # El nombre del fichero también puede esconder caracteres.
        findings += scan_line(path, 0, path.encode("utf-8", "surrogateescape"), policy)
        diff = git("diff", "--unified=0", "--text", "--no-color", "--no-ext-diff", "--no-textconv",
                   "--no-renames", base, head, "--", path)
        # Un blob con NUL que no es código se trata como binario.
        if b"\0" in diff and extension not in (".zig", ".rs", ".c", ".cpp", ".h", ".py", ".md", ".toml"):
            continue
        number = 0
        in_hunk = False
        for line in diff.split(b"\n"):
            hunk = HUNK.match(line)
            if hunk:
                number, in_hunk = int(hunk.group(1)), True
            elif in_hunk and line.startswith(b"+"):
                findings += scan_line(path, number, line[1:], policy)
                number += 1
    return [f for f in findings if not policy.waived(f)]


def main(argv: list[str]) -> int:
    if not argv or len(argv) > 2:
        print("uso: scan_changes.py BASE [HEAD]", file=sys.stderr)
        return 2
    try:
        os.chdir(git("rev-parse", "--show-toplevel").decode().strip())
        policy, _ = load_policy(POLICY if os.path.exists(POLICY) else None)
        findings = scan(argv[0], argv[1] if len(argv) == 2 else "HEAD", policy)
    except (subprocess.CalledProcessError, OSError) as error:
        print("scan_changes: %s" % error, file=sys.stderr)
        return 2
    blocking = 0
    for f in findings:
        blocking += f.severity == SEVERITY_BLOCK
        print("%s:%d:%d [%s/%s] %s" % (ascii(f.path)[1:-1], f.line, f.column, f.severity, f.kind, f.codepoint))
    print("scan_changes: %d hallazgos, %d bloqueantes" % (len(findings), blocking))
    return 1 if blocking else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
