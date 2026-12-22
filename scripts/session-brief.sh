#!/bin/bash
# session-brief.sh — print the 20-line state a session needs to start
# without archaeology (STATE.md + live checks that are cheap).
set -uo pipefail
cd "$(dirname "$0")/.."
echo "===== alloc-suite session brief $(date +%Y-%m-%d\ %H:%M) ====="
echo "--- git ---"
git log --oneline -3
ahead=$(git rev-list --count origin/main..main 2>/dev/null || echo "?")
echo "unpushed: $ahead"
echo "--- STATE.md ---"
sed -n '1,40p' STATE.md 2>/dev/null
echo "--- campaign ---"
if [ -f results/v12/run.log ]; then
  tail -2 results/v12/run.log
  ls results/v12/*.iai 2>/dev/null && echo "v1.2 IAI FILES PRESENT" || echo "no v1.2 numbers yet"
else
  echo "no campaign log"
fi
echo "--- CI (last 2) ---"
timeout 20 gh run list --limit 2 2>/dev/null | cut -c1-60 || echo "(gh unavailable)"
echo "===== end ====="
