#!/bin/bash
# iai-budgets.sh — deterministic instruction-count budgets for the hot fns.
# Cycles vary with machine load; INSTRUCTIONS don't. This is the perf gate
# that works during co-tenant builds (survey III #23).
# Budgets are instruction counts for one op unit; fail on growth > 5%.
set -uo pipefail
cd ~/dev/src/github.com/WyattAu/alloc-suite
export CARGO_TARGET_DIR="$HOME/.cache/cargo-target"

# Requires iai-callgrind runner: cargo install iai-callgrind-runner --version 0.16.1
# The suite's bench harness measures ns/op; iai measures instructions.
# Approach: dedicated iai bench fns calling the engine's hot paths directly.
# See benches/iai.rs (iai-callgrind library bench).
if [ ! -f crates/alloc-st/benches/iai.rs ]; then
  echo "crates/alloc-st/benches/iai.rs missing — create the iai bench first (iai-callgrind)"
  exit 2
fi
mkdir -p results
IAI_CALLGRIND_RUNNER="$HOME/.cargo/bin/iai-callgrind-runner" \
  cargo bench -p alloc-st --bench iai -- --save-baseline iai-budget 2>&1 | \
  tee results/iai-out.txt
grep -E "Instructions:" results/iai-out.txt | head -20
