#!/usr/bin/env bash
# Verificación por módulos. Las versiones exactas se fijan en docs/PLAN.md.
set -euo pipefail
cd "$(dirname "$0")"
ZIG=${ZIG:-zig}

command -v cargo >/dev/null || { echo "[verify] falta cargo (Rust toolchain)" >&2; exit 127; }
command -v "$ZIG" >/dev/null || { echo "[verify] falta Zig: $ZIG" >&2; exit 127; }

(cd packages/tamila && cargo test --workspace)
(cd tools && cargo test --workspace)
(cd third_party/kati/zig && "$ZIG" build test)
(cd engine/zigine/work && "$ZIG" build && "$ZIG" build test)
"$ZIG" build test
"$ZIG" build

# Capa de plataforma: tests, puerta de calidad y ABI comprobada desde C.
"$ZIG" build platform-test
# Escaneo completo del árbol: local. En CI solo se revisan las líneas nuevas.
[[ -n "${TAMILA_SKIP_FULL_SCAN:-}" ]] || "$ZIG" build platform-scan
make -C platform abi-check

if command -v goose >/dev/null; then
  goose --version
  if [[ -f tools/goose-language/tests/smoke.goose ]]; then
    goose check --offline tools/goose-language/tests/smoke.goose
  fi
else
  echo "[verify] Goose no está instalado; se omite smoke test del lenguaje" >&2
fi
