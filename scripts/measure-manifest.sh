#!/bin/bash
# measure-manifest.sh <artifact-dir> [tag] — emit the provenance record
# that BASELINES numbers must link to (expansion ledger #32).
#
# Every campaign number in BASELINES.md/results must resolve to
# (commit, machine, artifact hash). This script writes
# results/<tag>/MANIFEST.md for a finished artifact directory.
set -euo pipefail
dir=${1:?usage: measure-manifest.sh <artifact-dir> [tag]}
tag=${2:-$(basename "$dir")}
cd "$(dirname "$0")/.."
commit=$(git rev-parse HEAD)
branch=$(git branch --show-current)
host=$(hostname)
load=$(cut -d' ' -f1-3 /proc/loadavg)
cpu=$(grep -m1 "model name" /proc/cpuinfo | cut -d: -f2- | xargs)
{
  echo "# MANIFEST $tag"
  echo
  echo "| field | value |"
  echo "|---|---|"
  echo "| commit | \`$commit\` ($branch) |"
  echo "| host | $host |"
  echo "| cpu | $cpu |"
  echo "| load at manifest | $load |"
  echo "| made | $(date -u +%Y-%m-%dT%H:%M:%SZ) |"
  echo
  echo "## artifacts (sha256)"
  echo '```'
  ( cd "$dir" && find . -type f \( -name '*.iai' -o -name '*.json' -o -name '*.log' \) -print0 \
      | sort -z | xargs -0 -r sha256sum )
  echo '```'
} > "$dir/MANIFEST.md"
echo "manifest written: $dir/MANIFEST.md"
