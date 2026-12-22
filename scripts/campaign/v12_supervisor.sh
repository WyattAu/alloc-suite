#!/bin/bash
# Retry the v1.2 campaign until a valid canary-bracketed window arrives.
# Repo-resident on purpose: /tmp scripts didn't survive the 2026-12-23 reboot.
LOG=~/dev/src/github.com/WyattAu/alloc-suite/results/v12/run.log
cd ~/dev/src/github.com/WyattAu/alloc-suite
mkdir -p results/v12
for attempt in 2 3 4 5 6 7 8 9 10 11; do
  rm -f results/v12/valid.attempt
  echo "=== SUPERVISOR attempt $attempt $(date +%H:%M:%S) ===" >> "$LOG"
  scripts/campaign/baselines_v12.sh
  [ -f results/v12/valid.attempt ] && { echo "VALID WINDOW FOUND attempt $attempt $(date +%H:%M:%S)" >> "$LOG"; exit 0; }
  sleep 600
done
echo "EXHAUSTED: no valid window in 10 attempts $(date +%H:%M:%S)" >> "$LOG"
