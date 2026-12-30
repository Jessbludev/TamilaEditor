#!/usr/bin/env bash
# Orchestrator of the kati publication pipeline.
#
#   platform/scripts/build.sh [target]
#
# Steps, in order:
#   1. build the tools (kati-scan, kati-release)
#   2. run the publication gate: the tree must be free of hidden characters
#   3. generate the publication binaries for every target, or for one
#
# The gate is fail closed: a blocking finding stops the pipeline before any
# binary is produced. The sources are never modified; sanitised copies are
# staged separately when they are needed.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ZIG="${ZIG:-zig}"
TARGET="${1:-}"

cd "$ROOT"

echo "==> herramientas"
"$ZIG" build

echo "==> puerta de calidad (scan)"
"$ROOT/zig-out/bin/kati-scan" \
    --root "$ROOT" \
    --policy "$ROOT/platform/scan-policy.json" \
    --report "$ROOT/platform/binary/scan-report.json"

echo "==> binarios de publicacion"
if [ -n "$TARGET" ]; then
    "$ROOT/zig-out/bin/kati-release" \
        --targets "$ROOT/platform/targets" \
        --out "$ROOT/platform/binary/out" \
        --scan-report "$ROOT/platform/binary/scan-report.json" \
        --only "$TARGET"
else
    "$ROOT/zig-out/bin/kati-release" \
        --targets "$ROOT/platform/targets" \
        --out "$ROOT/platform/binary/out" \
        --scan-report "$ROOT/platform/binary/scan-report.json" \
        --allow-missing
fi

echo "==> listo"
