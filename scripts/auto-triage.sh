#!/bin/bash
# auto-triage.sh <binary> [args...] — run, and if it aborts, collect the
# full diagnostic bundle in one directory (defect #8 cost ~25 tool calls
# of manual archaeology; this makes it 1).
# usage: scripts/auto-triage.sh ~/.cache/cargo-target/debug/alloc-bench run --rounds 1 ...
set -uo pipefail
[ $# -ge 1 ] || { echo "usage: auto-triage.sh <binary> [args...]"; exit 2; }
BIN=$1; shift
OUT=${TRIAGE_DIR:-/tmp/opencode/triage-$(date +%Y%m%d-%H%M%S)}
mkdir -p "$OUT"

timeout "${TRIAGE_TIMEOUT:-300}" "$BIN" "$@" > "$OUT/run.out" 2> "$OUT/run.err"
rc=$?
echo "rc=$rc  artifacts: $OUT" > "$OUT/verdict.txt"

if [ "$rc" -ge 128 ] || [ "$rc" -eq 101 ]; then
  # abort/panic: gather the evidence channels
  { grep -aE "CHAIN-CORRUPT|ALLOC-OOM|SUPERPAGE-RESERVE|head-write|memory allocation of|panicked" "$OUT/run.err" "$OUT/run.out" 2>/dev/null || true; } > "$OUT/diagnostics.txt"
  { grep -aE "^  op\[[0-9]+\]" "$OUT/run.err" 2>/dev/null | tail -64 || true; } > "$OUT/op-ring.txt"
  coredumpctl list --no-pager 2>/dev/null | tail -1 | awk '{print $5}' > "$OUT/coredump-id.txt"
  cd_id=$(cat "$OUT/coredump-id.txt")
  if [ -n "${cd_id:-}" ]; then
    coredumpctl info "$cd_id" --no-pager 2>/dev/null | grep -aE "Signal|#[0-9]+ " | head -10 > "$OUT/backtrace.txt" || true
  fi
  echo "ABORT rc=$rc -> bundle complete" >> "$OUT/verdict.txt"
else
  echo "clean rc=$rc" >> "$OUT/verdict.txt"
fi
cat "$OUT/verdict.txt"
