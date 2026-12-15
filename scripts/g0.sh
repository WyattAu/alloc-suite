#!/usr/bin/env bash
# G0 protocol (docs/PRE-REG-G0.md): two runs, bench-hub ingest, compare.
# Exits nonzero if bench-hub flags a regression beyond the floor.
set -euo pipefail

ROUNDS="${ROUNDS:-9}"
OPS="${OPS:-1000000}"
SEED="${SEED:-0xDA7AB1A5}"
FLOOR="${FLOOR:-3.0}"
ST_ONLY="${ST_ONLY:-1}"
REPO="WyattAu/alloc-suite"
COMMIT="$(git rev-parse HEAD)"
ROOT="$(pwd)"
RESULTS="${RESULTS:-$ROOT/results}/${PASS:-g0}"
mkdir -p "$RESULTS/g0a" "$RESULTS/g0b"

BIN="${CARGO_TARGET_DIR:-$ROOT/target}/release/alloc-bench"
[ -x "$BIN" ] || { echo "build first: cargo build --release" >&2; exit 2; }

FLAGS=(run --rounds "$ROUNDS" --ops "$OPS" --seed "$SEED" --out "$RESULTS/g0.iai")
if [ "$ST_ONLY" = "1" ]; then FLAGS+=(--st-only); fi

echo "== run A"; "$BIN" "${FLAGS[@]}" 2>&1 | tee "$RESULTS/g0a.log"
cp "$RESULTS/g0.iai" "$RESULTS/g0a/iai.txt"
echo "== run B"; "$BIN" "${FLAGS[@]}" 2>&1 | tee "$RESULTS/g0b.log"
cp "$RESULTS/g0.iai" "$RESULTS/g0b/iai.txt"

BH="${BENCH_HUB:-bench-hub}"
"$BH" ingest --repo "$REPO" --commit "$COMMIT" --iai "$RESULTS/g0a/iai.txt" --results-dir "$RESULTS/g0a"
"$BH" ingest --repo "$REPO" --commit "$COMMIT" --iai "$RESULTS/g0b/iai.txt" --results-dir "$RESULTS/g0b"

BASE=$(find "$RESULTS/g0a" -name '*.json' | head -1)
HEAD=$(find "$RESULTS/g0b" -name '*.json' | head -1)
echo "== compare (floor ${FLOOR}%)"
"$BH" compare --base "$BASE" --head "$HEAD" --floor "$FLOOR"
