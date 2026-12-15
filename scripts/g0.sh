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
# -c safe.directory: systemd services get no HOME, so global gitconfig
# fixes don't apply (host01 nightly #1 lesson, 2026-12-15)
COMMIT="$(git -c safe.directory="$(pwd)" rev-parse HEAD)"
ROOT="$(pwd)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/cargo-target}"
RESULTS="${RESULTS:-$ROOT/results}/${PASS:-g0}"
mkdir -p "$RESULTS/g0a" "$RESULTS/g0b"

BIN="$CARGO_TARGET_DIR/release/alloc-bench"
[ -x "$BIN" ] || { echo "build first: cargo build --release" >&2; exit 2; }

FLAGS=(run --rounds "$ROUNDS" --ops "$OPS" --seed "$SEED" --out "$RESULTS/g0.iai")
if [ "$ST_ONLY" = "1" ]; then FLAGS+=(--st-only); fi
if [ -n "$PIN_CORES" ]; then BIN=(taskset -c "$PIN_CORES" "$BIN"); else BIN=("$BIN"); fi
CAL_FLOOR="${CAL_FLOOR:-2.0}"

# Wait for a quiet window (amendment v4): two consecutive calibrations
# within CAL_FLOOR. Returns nonzero if none found within CAL_TRIES tries.
wait_quiet() {
  local tries="${CAL_TRIES:-10}"
  local prev=""
  local i d ok c
  for i in $(seq 1 "$tries"); do
    c="$("${BIN[@]}" calibrate --millis 2000)"
    if [ -n "$prev" ]; then
      d=$(awk -v a="$prev" -v b="$c" 'BEGIN { m = (a < b) ? a : b; d = (a > b ? a - b : b - a); printf "%.2f", (d / m) * 100 }')
      echo "quiet-check $i: cal $c drift ${d}%"
      ok=$(awk -v dd="$d" -v f="$CAL_FLOOR" 'BEGIN { print (dd <= f) ? 1 : 0 }')
      [ "$ok" = "1" ] && return 0
    else
      echo "quiet-check $i: cal $c"
    fi
    prev="$c"
    sleep "${CAL_RETRY_SLEEP:-20}"
  done
  echo "no quiet window in $tries tries" >&2
  return 4
}

echo "== calibration A"
wait_quiet || exit 4
CAL_A="$("${BIN[@]}" calibrate --millis 2000)"
echo "$CAL_A" > "$RESULTS/cal_a.txt"
echo "== run A (cores: ${PIN_CORES:-auto}, cal $CAL_A)"
"${BIN[@]}" "${FLAGS[@]}" 2>&1 | tee "$RESULTS/g0a.log"
cp "$RESULTS/g0.iai" "$RESULTS/g0a/iai.txt"
echo "== calibration B"
wait_quiet || exit 4
CAL_B="$("${BIN[@]}" calibrate --millis 2000)"
echo "$CAL_B" > "$RESULTS/cal_b.txt"
echo "== run B (cal $CAL_B)"
"${BIN[@]}" "${FLAGS[@]}" 2>&1 | tee "$RESULTS/g0b.log"
cp "$RESULTS/g0.iai" "$RESULTS/g0b/iai.txt"

# Calibration canary gate (PRE-REG-G0 amendment v4): machine state must
# match across the pair, else the runs are void — exit 3.
DRIFT=$(awk -v a="$CAL_A" -v b="$CAL_B" 'BEGIN { m = (a < b) ? a : b; if (m <= 0) { print 999 } else { d = (a > b ? a - b : b - a); printf "%.2f", (d / m) * 100 } }')
echo "== calibration drift: ${DRIFT}% (floor ${CAL_FLOOR}%)"
VOID=$(awk -v d="$DRIFT" -v f="$CAL_FLOOR" 'BEGIN { print (d > f) ? 1 : 0 }')
if [ "$VOID" = "1" ]; then
  echo "VOID: machine state drifted between runs; rerun in a quiet window" >&2
  exit 3
fi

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
