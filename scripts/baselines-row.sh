#!/bin/bash
# baselines-row.sh <results/v12 dir> [variant-a-name] [variant-b-name]
# Format the BASELINES.md v1.2 row + manifest from campaign artifacts.
# Reads st.iai / mi.iai (bench-hub iai text: "<workload> <metric> <value>").
set -euo pipefail
dir=${1:?usage: baselines-row.sh <results/v12 dir> [a-name] [b-name]}
a=${2:-alloc-st}
b=${3:-mimalloc}
[ -f "$dir/st.iai" ] && [ -f "$dir/mi.iai" ] || { echo "missing $dir/{st,mi}.iai" >&2; exit 1; }

# join by workload NAME (the variants emit different workload sets/orderings;
# a positional paste silently misaligns rows — found 2026-12-26)
awk -v A="$a" -v B="$b" '
  FNR==NR { if ($1 != "suite_peak_rss_kb") v[$1] = $3 + 0; next }
  $1 == "suite_peak_rss_kb" { next }
  ($1 in v) && $3 > 0 {
    r = v[$1] / ($3 + 0)
    printf "| %s | %s | %s | %.2fx |\n", $1, v[$1], $3, r
    la += log(v[$1]); lb += log($3 + 0); n++
  }
  END { }' "$dir/st.iai" "$dir/mi.iai"
awk -v A="$a" -v B="$b" '
  FNR==NR { if ($1 != "suite_peak_rss_kb") v[$1] = $3 + 0; next }
  $1 == "suite_peak_rss_kb" { next }
  ($1 in v) && $3 > 0 { la += log(v[$1]); lb += log($3 + 0); n++ }
  END { if (n > 0) printf "\ngeomean ratio (%s / %s): %.2fx over %d workloads -- kill criterion: <= 1.3x\n", A, B, exp(la/n)/exp(lb/n), n }' "$dir/st.iai" "$dir/mi.iai" | tail -1
echo
echo "Attach the manifest: scripts/measure-manifest.sh $dir v1.2"
