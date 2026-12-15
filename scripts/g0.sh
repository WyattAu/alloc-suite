#!/usr/bin/env bash
# G0 protocol (docs/PRE-REG-G0.md, amendment v2): two runs, bench-hub
# ingest, compare. Exits nonzero if bench-hub flags a regression beyond
# the floor. Amended 2026-12-15 after hosting01 ST-pass FAIL: core pinning
# + settle window added; CARGO_TARGET_DIR defaulted to the estate shared
# dedup target. See PRE-REG-G0.md addendum.
set -euo pipefail

ROUNDS="${ROUNDS:-9}"
OPS="${OPS:-1000000}"
SEED="${SEED:-0xDA7AB1A5}"
FLOOR="${FLOOR:-3.0}"
ST_ONLY="${ST_ONLY:-1}"
PIN_CORES="${PIN_CORES:-}"
SETTLE_SECS="${SETTLE_SECS:-2}"
REPO="WyattAu/alloc-suite"
COMMIT="$(git rev-parse HEAD)"
ROOT="$(pwd)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/cargo-target}"
RESULTS="${RESULTS:-$ROOT/results}/${PASS:-g0}"
mkdir -p "$RESULTS/g0a" "$RESULTS/g0b"

BIN="$CARGO_TARGET_DIR/release/alloc-bench"
[ -x "$BIN" ] || { echo "build first: cargo build --release" >&2; exit 2; }

FLAGS=(run --rounds "$ROUNDS" --ops "$OPS" --seed "$SEED" --out "$RESULTS/g0.iai")
if [ "$ST_ONLY" = "1" ]; then FLAGS+=(--st-only); fi
if [ -n "$PIN_CORES" ]; then BIN=(taskset -c "$PIN_CORES" "$BIN"); else BIN=("$BIN"); fi

echo "== run A (cores: ${PIN_CORES:-auto})"
sleep "$SETTLE_SECS"
"${BIN[@]}" "${FLAGS[@]}" 2>&1 | tee "$RESULTS/g0a.log"
cp "$RESULTS/g0.iai" "$RESULTS/g0a/iai.txt"
echo "== run B"
"${BIN[@]}" "${FLAGS[@]}" 2>&1 | tee "$RESULTS/g0b.log"
cp "$RESULTS/g0.iai" "$RESULTS/g0b/iai.txt"

BH="${BENCH_HUB:-bench-hub}"
if [ "${SKIP_HUB:-0}" = "1" ]; then
  echo "== SKIP_HUB=1: iai files are the deliverable (ingest+compare happens locally)"
  exit 0
fi
"$BH" ingest --repo "$REPO" --commit "$COMMIT" --iai "$RESULTS/g0a/iai.txt" --results-dir "$RESULTS/g0a"
"$BH" ingest --repo "$REPO" --commit "$COMMIT" --iai "$RESULTS/g0b/iai.txt" --results-dir "$RESULTS/g0b"

BASE=$(find "$RESULTS/g0a" -name '*.json' | head -1)
HEAD=$(find "$RESULTS/g0b" -name '*.json' | head -1)
echo "== compare (floor ${FLOOR}%)"
"$BH" compare --base "$BASE" --head "$HEAD" --floor "$FLOOR"
