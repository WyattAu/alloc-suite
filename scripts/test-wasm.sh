#!/usr/bin/env bash
# Run alloc-core's wasm-capable tests under wasmtime (wasm32-wasip1).
# Adopted from the alloc-kit pattern (io-lanes: wasm tests where a runner
# exists — build-only claims must be labelled, run claims must run).
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/cargo-target}"
FEATURES="${FEATURES:-base-static}"
CARGO_TARGET_WASM32_WASIP1_RUNNER=wasmtime \
  cargo test --release -p alloc-core --target wasm32-wasip1 --features "$FEATURES"
echo "== wasm32-unknown-unknown build gate"
cargo build --release -p alloc-core --target wasm32-unknown-unknown --features "$FEATURES"
