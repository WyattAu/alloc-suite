#!/bin/bash
# audit-counters.sh — every DIAG counter must be READ somewhere.
#
# The #8 lesson mechanized (survey IV F#52): 608,844 heal events went
# unnoticed because nothing read the counter. An unread counter is a
# silent mask. This audit lists each DIAG_* static definition and where
# it is read (report line, abort print, test assertion, or gdb doc).
set -uo pipefail
cd "$(dirname "$0")/.."
fail=0
for sym in $(grep -rhoE "^pub static DIAG_[A-Z_]+|^pub static DIAG_LOG_[A-Z]+" crates/alloc-st/src/lib.rs crates/alloc-st/src/global.rs | awk '{print $3}' | sort -u); do
  # count reads: uses minus the one definition in src
  uses=$(grep -rE "\\b${sym}\\b" crates/ --include="*.rs" | grep -vE "^crates/alloc-st/src/(lib|global)\.rs:[0-9]+:pub static ${sym}" | wc -l)
  if [ "$uses" -eq 0 ]; then
    echo "UNREAD  $sym (definition exists, no reader)"
    fail=1
  else
    printf "ok      %-24s %s reader(s)\n" "$sym" "$uses"
  fi
done
[ "$fail" -eq 0 ] && echo "audit-counters: all counters are read" || { echo "audit-counters: FAIL (silent masks)" >&2; exit 1; }
