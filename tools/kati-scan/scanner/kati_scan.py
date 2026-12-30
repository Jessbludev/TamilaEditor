#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Unified Unicode/asset scanner for the kati repository.

Walks a tree, applies a policy, reports hidden characters, homoglyphs,
mojibake, emoji tag smuggling and image metadata, and can stage sanitised
copies without ever touching the source tree.

    python3 tools/scanner/kati_scan.py --root . --policy platform/scan-policy.json

Exit codes:
    0  no blocking findings
    1  blocking findings (or warnings, with --fail-on warn)
    2  scanner error
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from scanlib import (  # noqa: E402
    Finding,
    Policy,
    SEVERITY_BLOCK,
    SEVERITY_INFO,
    SEVERITY_WARN,
    SCHEMA,
    decode_text,
    is_binary,
    iter_files,
    sanitize_text,
    scan_emoji_tags,
    scan_png_bytes,
    scan_text,
)

TOOL = "kati-scan/1.0.0"
IMAGE_EXTENSIONS = {".png", ".jpg", ".jpeg", ".webp", ".svg"}


def load_policy(path: str | None) -> tuple[Policy, str | None]:
    if not path:
        return Policy(), None
    with open(path, "rb") as fh:
        raw = fh.read()
    digest = hashlib.sha256(raw).hexdigest()
    try:
        data = json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise SystemExit("kati-scan: policy invalida: %s" % exc)
    return Policy.from_dict(data), digest


def scan_root(root: str, policy: Policy, stage_dir: str | None) -> dict:
    findings = []
    skipped = []
    staged = []
    files_scanned = 0
    root = os.path.abspath(root)

    for rel, abspath, size, is_link in iter_files(root, policy):
        if is_link:
            target = os.readlink(abspath)
            escaping = os.path.isabs(target) or ".." in target.split(os.sep)
            findings.append(Finding(
                path=rel, kind="SYMLINK",
                severity=SEVERITY_BLOCK if escaping else SEVERITY_WARN,
                codepoint="SYMLINK", sample=target,
                detail="enlace simbolico que escapa del arbol" if escaping
                       else "enlace simbolico (no se sigue)",
            ))
            continue

        if size > policy.max_file_bytes:
            skipped.append({"path": rel, "reason": "too_large"})
            continue

        ext = os.path.splitext(rel)[1].lower()
        is_image = ext in IMAGE_EXTENSIONS
        if ext in policy.binary_extensions and not is_image:
            skipped.append({"path": rel, "reason": "binary_extension"})
            continue

        try:
            with open(abspath, "rb") as fh:
                data = fh.read()
        except OSError as exc:
            skipped.append({"path": rel, "reason": "unreadable: %s" % exc.strerror})
            continue

        if is_binary(data):
            skipped.append({"path": rel, "reason": "binary_content"})
            continue

        if is_image:
            if not policy.image_metadata_scan:
                skipped.append({"path": rel, "reason": "image_scan_disabled"})
                continue
            if ext == ".png":
                img_findings, _stats = scan_png_bytes(rel, data, policy)
                findings.extend(img_findings)
            else:
                text, _bad = decode_text(data)
                findings.extend(scan_text(text, rel, policy))
            files_scanned += 1
            continue

        text, had_error = decode_text(data)
        files_scanned += 1
        if had_error:
            findings.append(Finding(
                path=rel, kind="INVALID_UTF8", severity=SEVERITY_BLOCK,
                codepoint="UTF-8", detail="el fichero no es UTF-8 valido",
            ))
        findings.extend(scan_text(text, rel, policy))
        if policy.emoji_scan:
            findings.extend(scan_emoji_tags(text, rel))

        if stage_dir is not None:
            cleaned = sanitize_text(text, rel, policy)
            if cleaned != text:
                out_path = os.path.join(stage_dir, rel)
                os.makedirs(os.path.dirname(out_path), exist_ok=True)
                with open(out_path, "w", encoding="utf-8", newline="") as fh:
                    fh.write(cleaned)
                staged.append(rel)

    findings = [f for f in findings if not policy.waived(f)]
    findings.sort(key=lambda f: (f.path, f.line, f.column, f.kind))
    skipped.sort(key=lambda s: s["path"])

    blocking = sum(1 for f in findings if f.severity == SEVERITY_BLOCK)
    warnings = sum(1 for f in findings if f.severity == SEVERITY_WARN)
    return {
        "schema": SCHEMA,
        "tool": TOOL,
        "root": os.path.basename(root.rstrip("/")) or ".",
        "counts": {
            "files_scanned": files_scanned,
            "files_skipped": len(skipped),
            "findings": len(findings),
            "blocking": blocking,
            "warnings": warnings,
            "staged": len(staged),
        },
        "findings": [f.to_dict() for f in findings],
        "skipped": skipped,
        "staged": staged,
        "clean": blocking == 0,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Escaner Unicode y assets de kati (salida UTF-8).")
    parser.add_argument("--root", default=".", help="arbol a escanear")
    parser.add_argument("--policy", help="fichero de politica JSON")
    parser.add_argument("--json", action="store_true", help="informe en JSON")
    parser.add_argument("--out", help="escribe el informe JSON en este fichero")
    parser.add_argument("--stage", help="directorio donde escribir copias saneadas (nunca toca el origen)")
    parser.add_argument("--fail-on", choices=("block", "warn", "none"), default="block")
    parser.add_argument("--quiet", action="store_true")
    args = parser.parse_args(argv)

    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")

    try:
        policy, policy_digest = load_policy(args.policy)
    except SystemExit as exc:
        print(str(exc), file=sys.stderr)
        return 2

    if not os.path.isdir(args.root):
        print("kati-scan: la raiz %s no existe" % args.root, file=sys.stderr)
        return 2

    report = scan_root(args.root, policy, args.stage)
    report["policy"] = {"path": args.policy or "", "sha256": policy_digest or ""}

    payload = json.dumps(report, ensure_ascii=False, indent=2) + "\n"
    if args.out:
        with open(args.out, "w", encoding="utf-8") as fh:
            fh.write(payload)

    if not args.quiet:
        if args.json:
            sys.stdout.write(payload)
        else:
            counts = report["counts"]
            lines = [
                "ENCODING: UTF-8 | FINDINGS: %d (block %d, warn %d)"
                % (counts["findings"], counts["blocking"], counts["warnings"]),
                "FILES: scanned %d | skipped %d | staged %d"
                % (counts["files_scanned"], counts["files_skipped"], counts["staged"]),
            ]
            for f in report["findings"]:
                lines.append("%s:L%d:C%d [%s/%s] %s %s - %s" % (
                    f["path"], f["line"], f["column"], f["severity"], f["kind"],
                    f["codepoint"], f["sample"], f["detail"]))
            for s in report["skipped"]:
                lines.append("%s: SKIPPED (%s)" % (s["path"], s["reason"]))
            sys.stdout.write("\n".join(lines) + "\n")

    if args.fail_on == "none":
        return 0
    if args.fail_on == "warn" and report["counts"]["warnings"] > 0:
        return 1
    if report["counts"]["blocking"] > 0:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
