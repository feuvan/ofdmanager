#!/usr/bin/env bash
# Build crates/ofd-wasm for wasm32-unknown-unknown and generate JS/TS bindings
# into apps/web/src/wasm/, plus copy public demo fixtures and optional SIL OFL
# fallback fonts into apps/web/public/.
#
# Usage:
#   scripts/build-wasm.sh            # release build (default)
#   scripts/build-wasm.sh --debug    # faster debug build for local iteration
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

PROFILE="wasm-release"
CARGO_FLAGS=(--profile wasm-release)
if [[ "${1:-}" == "--debug" ]]; then
  PROFILE="debug"
  CARGO_FLAGS=()
fi

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "ERROR: wasm-bindgen CLI not found in PATH." >&2
  echo "Install version 0.2.126 via:" >&2
  echo "  cargo install --locked wasm-bindgen-cli --version 0.2.126" >&2
  exit 1
fi

echo "==> Building ofd-wasm (wasm32-unknown-unknown, ${PROFILE})..."
cargo build -p ofd-wasm --target wasm32-unknown-unknown --locked "${CARGO_FLAGS[@]}"

WASM_IN="target/wasm32-unknown-unknown/${PROFILE}/ofd_wasm.wasm"
OUT_DIR="apps/web/src/wasm"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"

echo "==> Generating wasm-bindgen JS/TS bindings into ${OUT_DIR}..."
wasm-bindgen \
  --target web \
  --out-dir "$OUT_DIR" \
  --out-name ofd_wasm \
  "$WASM_IN"

if command -v wasm-opt >/dev/null 2>&1 && [[ "$PROFILE" != "debug" ]]; then
  echo "==> Optimizing WASM binary with wasm-opt -Oz..."
  wasm-opt -Oz -o "${OUT_DIR}/ofd_wasm_bg.wasm" "${OUT_DIR}/ofd_wasm_bg.wasm"
fi

# Copy public sample OFD fixtures (verified Apache-2.0 upstream test files)
SAMPLES_DIR="apps/web/public/samples"
mkdir -p "$SAMPLES_DIR"
for f in v4-ride-right.ofd invoice-like.ofd multi-999.ofd; do
  if [[ -f "fixtures/${f}" ]]; then
    cp "fixtures/${f}" "${SAMPLES_DIR}/${f}"
  fi
done

# Copy SIL OFL 1.1 Noto SC fallback fonts if fetched locally
FONTS_SRC="crates/ofd-core/assets/fonts"
FONTS_DST="apps/web/public/fonts"
mkdir -p "$FONTS_DST"
for f in NotoSerifSC-Regular.otf NotoSansSC-Regular.otf OFL-1.1.txt; do
  if [[ -f "${FONTS_SRC}/${f}" ]]; then
    cp "${FONTS_SRC}/${f}" "${FONTS_DST}/${f}"
  fi
done

WASM_SIZE=$(wc -c < "${OUT_DIR}/ofd_wasm_bg.wasm" | tr -d ' ')
echo "==> Done: ${OUT_DIR}/ofd_wasm_bg.wasm (${WASM_SIZE} bytes)"
