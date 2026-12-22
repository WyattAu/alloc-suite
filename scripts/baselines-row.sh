#!/bin/bash
# baselines-row.sh <results/v12 dir> [variant-a-name] [variant-b-name]
# Format the BASELINES.md v1.2 row + manifest from campaign artifacts.
# Reads st.iai / mi.iai (bench-hub iai text: "<workload> <metric> <value>").
set -euo pipefail
dir=${1:?usage: baselines-row.sh <results/v12 dir> [a-name] [b-name]}
a=${2:-alloc-st}
b=${3:-mimalloc}
[ -f "$dir/st.iai" ] && [ -f "$dir/mi.iai" ] || { echo "missing $dir/{st,mi}.iai" >&2; exit 1; }

paste <(awk '{print $1, $3}' "$dir/st.iai") <(awk '{print $3}' "$dir/mi.iai") |
  awk -v A="$a" -v B="$b" '
    BEGIN { print "| workload | " A " | " B " | ratio |"; print "|---|---|---|---|"; n=0; la=0; lb=0 }
    $2 > 0 && $3 > 0 {
      r = $2 / $3; printf "| %s | %s | %s | %.2fx |\n", $1, $2, $3, r
      la += log($2); lb += log($3); n++
    }
    END {
      if (n > 0) printf "\ngeomean ratio (%s / %s): %.2fx  -- kill criterion: <= 1.3x\n", A, B, exp(la/n)/exp(lb/n)
    }'
echo
echo "Attach the manifest: scripts/measure-manifest.sh $dir v1.2"
