#!/usr/bin/env bash
# Noise map: extraction of calibration values + drift from every recorded
# G0 attempt (ADR-0008: hosting01 ST attempts are noise-map collection).
# Prints hour, host, pass, cal_a, cal_b, drift — chronological.
set -euo pipefail
cd "$(dirname "$0")/.."
RESULTS="${RESULTS:-$ROOT/results}"
RESULTS="$(pwd)/results"
[ -d "$RESULTS" ] || { echo "no results dir"; exit 0; }
find "$RESULTS" -name 'cal_*.txt' | sort | while read -r f; do
  dir=$(dirname "$f")
  host_pass=$(basename "$(dirname "$dir")")
  hour="?"
  log="$dir/g0a.log"
  [ -f "$log" ] || log="$dir/../g0a.log"
  a=$(cat "$dir/cal_a.txt" 2>/dev/null || echo 0)
  b=$(cat "$dir/cal_b.txt" 2>/dev/null || echo 0)
  drift=$(awk -v a="$a" -v b="$b" 'BEGIN { m = (a<b)?a:b; if (m<=0) print "n/a"; else { d=(a>b)?a-b:b-a; printf "%.1f", d/m*100 } }')
  printf "%-22s calA=%-12s calB=%-12s drift=%s%%\n" "$host_pass" "$a" "$b" "$drift"
done | sort
