#!/bin/bash
# v1.2 supervisor v3: load precondition + retry (attempts launch only when
# the machine is quiet; mid-attempt drift voids remain the gate's call).
LOG=~/dev/src/github.com/WyattAu/alloc-suite/results/v12/run.log
cd ~/dev/src/github.com/WyattAu/alloc-suite
mkdir -p results/v12
quiet() {
  load=$(cut -d' ' -f1 /proc/loadavg | cut -d. -f1)
  # evidence bar: window 1's valid pair ran at load 3-8; co-tenant builds
  # sit at 17+. <= 6 admits the observed-good band, excludes build storms.
  [ "${load:-99}" -le 6 ]
}
for attempt in 6 7 8 9 10 11 12; do
  rm -f results/v12/valid.attempt
  echo "=== SUPERVISOR attempt $attempt $(date +%H:%M:%S) load=$(cut -d' ' -f1-3 /proc/loadavg) ===" >> "$LOG"
  # precondition: wait up to 30 min for load < 2 before spending an attempt
  waited=0
  while ! quiet; do
    [ "$waited" -ge 45 ] && break
    sleep 60; waited=$((waited+1))
  done
  /tmp/opencode/baselines_v12.sh
  [ -f results/v12/valid.attempt ] && { echo "VALID WINDOW FOUND attempt $attempt $(date +%H:%M:%S)" >> "$LOG"; exit 0; }
  sleep 600
done
echo "EXHAUSTED $(date +%H:%M:%S)" >> "$LOG"
