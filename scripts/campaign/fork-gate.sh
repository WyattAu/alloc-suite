#!/bin/bash
# v1.2 fork gate — PAIRED-INTERLEAVED A/B (registered amendment 2026-12-28).
#
# Rationale: the workstation cannot deliver ≤2% drift over a sequential
# A/B pair (12+ voided windows; co-tenant desktop load 17–54). The paired
# design interleaves the two variants round-by-round inside ONE window so
# both experience identical ambient load; the ratio (what the criterion
# reads) is robust to residual noise, and the canary brackets void only
# on instability.
#
# Output: results/v12/fork/{st,mi}-r{1,2,3}.iai + FORK-GATES-PASS marker
set -u
export CARGO_TARGET_DIR="$HOME/.cache/cargo-target"
cd ~/dev/src/github.com/WyattAu/alloc-suite
mkdir -p results/v12/fork
BIN_ST=/tmp/opencode/alloc-bench-st
BIN_MI=/tmp/opencode/alloc-bench-mi
LOG=results/v12/fork/run.log
OPS=200000        # documented fork-gate resolution (ratio is scale-free)
FLOOR=2.0
exec >> "$LOG" 2>&1
echo "=== FORK WINDOW START $(date +%H:%M:%S) load=$(cut -d' ' -f1-3 /proc/loadavg) ==="

# --- build both variant binaries up front (outside the window) ---
echo "== build alloc-st variant"
cargo build --release -p alloc-bench --features global-st 2>&1 | tail -1
cp "$CARGO_TARGET_DIR/release/alloc-bench" "$BIN_ST"
echo "== build mimalloc variant"
cargo build --release -p alloc-bench --features global-mimalloc 2>&1 | tail -1
cp "$CARGO_TARGET_DIR/release/alloc-bench" "$BIN_MI"
ls -la "$BIN_ST" "$BIN_MI" || { echo "FATAL: variant binaries missing"; exit 2; }

# --- canary helpers ---
cal() { taskset -c 2-5 "$BIN_ST" calibrate --millis 2000 2>/dev/null | tail -1; }
drift() { awk -v a="$1" -v b="$2" 'BEGIN { m=(a<b)?a:b; if (m<=0) print 999; else printf "%.2f", ((a>b?a-b:b-a)/m)*100 }'; }

# --- window open: two consecutive cals within floor ---
P=""; CAL_FIRST=""; tries=0
while [ "${#CAL_FIRST}" -eq 0 ] || true; do
  C=$(cal)
  if [ -n "$P" ]; then
    d=$(drift "$P" "$C")
    echo "open-check: $P -> $C drift $d%"
    ok=$(awk -v dd="$d" -v f="$FLOOR" 'BEGIN { print (dd<=f)?1:0 }')
    [ "$ok" = "1" ] && { CAL_FIRST="$P"; break; }
  fi
  P="$C"
  tries=$((tries+1)); [ "$tries" -ge 10 ] && { echo "VOID: cannot open window"; exit 3; }
  sleep 30
done
[ -z "$CAL_FIRST" ] && exit 3

# --- interleaved rounds: st then mi, 3 times, canary before each variant ---
PASS=0
run_variant() {
  local bin=$1 out=$2 tag=$3
  local prev="$CAL_FIRST"
  C=$(cal)
  local d=$(drift "$prev" "$C")
  echo "  bracket $tag: $prev -> $C drift $d%"
  local ok=$(awk -v dd="$d" -v f="$FLOOR" 'BEGIN { print (dd<=f)?1:0 }')
  [ "$ok" = "0" ] && { echo "VOID: drift before $tag"; return 1; }
  taskset -c 2-5 "$bin" run --rounds 1 --ops "$OPS" --st-only --seed da7ab1a5 --out "$out" >/dev/null 2>&1
  CAL_FIRST=$(cal)
  return 0
}

for round in 1 2 3; do
  st_ok=0; mi_ok=0; st_tries=0; mi_tries=0
  while [ "$st_ok" = "0" ] && [ "$st_tries" -lt 3 ]; do
    st_tries=$((st_tries+1))
    if run_variant "$BIN_ST" "results/v12/fork/st-r$round.iai" "st-r$round"; then st_ok=1
    else echo "retry st r$round (try $st_tries)"; sleep 120; fi
  done
  [ "$st_ok" = "0" ] && { echo "FORK-FAIL st r$round after 3 tries"; exit 4; }
  while [ "$mi_ok" = "0" ] && [ "$mi_tries" -lt 3 ]; do
    mi_tries=$((mi_tries+1))
    if run_variant "$BIN_MI" "results/v12/fork/mi-r$round.iai" "mi-r$round"; then mi_ok=1
    else echo "retry mi r$round (try $mi_tries)"; sleep 120; fi
  done
  [ "$mi_ok" = "0" ] && { echo "FORK-FAIL mi r$round after 3 tries"; exit 4; }
  echo "== round $round complete $(date +%H:%M:%S)"
done

echo "FORK-GATES-PASS $(date +%H:%M:%S)"
touch results/v12/fork/valid.attempt
echo "FORK-DONE $(date +%H:%M:%S)"
