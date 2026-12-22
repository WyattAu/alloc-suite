#!/bin/bash
# BASELINES v1.2: ADR-0013 engine vs mimalloc, canary-bracketed pair.
# Protocol: docs/BASELINES.md — workstation, pinned 2-5, ST-only,
# min-of-5 per round x 3 interleaved rounds, seed 0xDA7AB1A5.
# This file lives in the repo: /tmp scripts are lost to reboots (2026-12-23).
set -u
export CARGO_TARGET_DIR="$HOME/.cache/cargo-target"
cd ~/dev/src/github.com/WyattAu/alloc-suite
mkdir -p results/v12
BIN=~/.cache/cargo-target/release/alloc-bench
LOG=results/v12/run.log
FLOOR=2.0
exec >> "$LOG" 2>&1
echo "=== v1.2 START $(date +%H:%M:%S) load=$(cut -d' ' -f1-3 /proc/loadavg) ==="

wait_quiet() {
  local prev="" c d ok
  for i in 1 2 3 4 5 6; do
    c="$("$BIN" calibrate --millis 2000 | tail -1)"
    if [ -n "$prev" ]; then
      d=$(awk -v a="$prev" -v b="$c" 'BEGIN { m = (a<b)?a:b; d=(a>b?a-b:b-a); printf "%.2f", (d/m)*100 }')
      echo "quiet-check $i: cal $c drift ${d}%"
      ok=$(awk -v dd="$d" -v f="$FLOOR" 'BEGIN { print (dd<=f)?1:0 }')
      [ "$ok" = "1" ] && return 0
    else
      echo "quiet-check $i: cal $c"
    fi
    prev="$c"
    sleep 20
  done
  return 1
}

echo "== build global-st"
cargo build --release -p alloc-bench --features global-st 2>&1 | tail -1
wait_quiet || { echo "VOID: no quiet window (st)"; exit 3; }
CAL_A="$("$BIN" calibrate --millis 2000 | tail -1)"
echo "== run A alloc-st (cal $CAL_A)"
taskset -c 2-5 "$BIN" run --rounds 3 --st-only --seed da7ab1a5 --out results/v12/st.iai | tail -4
CAL_B="$("$BIN" calibrate --millis 2000 | tail -1)"
D_AB=$(awk -v a="$CAL_A" -v b="$CAL_B" 'BEGIN { m=(a<b)?a:b; printf "%.2f", ((a>b?a-b:b-a)/m)*100 }')
echo "cal A=$CAL_A B=$CAL_B drift ${D_AB}%"

echo "== build global-mimalloc"
cargo build --release -p alloc-bench --features global-mimalloc 2>&1 | tail -1
wait_quiet || { echo "VOID: no quiet window (mi)"; exit 3; }
CAL_C="$("$BIN" calibrate --millis 2000 | tail -1)"
D_BC=$(awk -v a="$CAL_B" -v b="$CAL_C" 'BEGIN { m=(a<b)?a:b; printf "%.2f", ((a>b?a-b:b-a)/m)*100 }')
echo "cal C=$CAL_C drift B->C ${D_BC}% (floor $FLOOR)"
V=$(awk -v d="$D_BC" -v f="$FLOOR" 'BEGIN { print (d>f)?1:0 }')
[ "$V" = "1" ] && { echo "VOID: machine drifted between variants"; exit 3; }
echo "== run B mimalloc (cal $CAL_C)"
taskset -c 2-5 "$BIN" run --rounds 3 --seed da7ab1a5 --out results/v12/mi.iai | tail -4
CAL_D="$("$BIN" calibrate --millis 2000 | tail -1)"
D_CD=$(awk -v a="$CAL_C" -v b="$CAL_D" 'BEGIN { m=(a<b)?a:b; printf "%.2f", ((a>b?a-b:b-a)/m)*100 }')
echo "cal D=$CAL_D drift C->D ${D_CD}%"
V=$(awk -v d="$D_CD" -v f="$FLOOR" 'BEGIN { print (d>f)?1:0 }')
[ "$V" = "1" ] && { echo "VOID: machine drifted after mimalloc run"; exit 3; }

echo "V12-GATES-PASS $(date +%H:%M:%S)"
touch results/v12/valid.attempt
echo "V12-DONE $(date +%H:%M:%S)"
