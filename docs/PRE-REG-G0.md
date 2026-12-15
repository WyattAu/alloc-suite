# PRE-REG-G0 — harness reproducibility (pre-registered before first run)

Status: REGISTERED 2026-12-15 · Gate: G0 · Claim under test: *the harness is
trustworthy* — same binary, same host, two runs, results within ±3%.

This file is written before any measurement is analyzed (ml-experiments
discipline: instrument → data → canary → pre-registration). Amendments after
first analysis require a dated addendum below, never silent edits.

## Claim

For every `Ready` workload in the `g0` suite, two independent runs of the
same release binary on the same pinned host produce per-workload minimum
`per_op_ns` differing by at most 3% relative to the smaller value:

```
|a - b| / min(a, b) <= 0.03
```

## Protocol (fixed)

1. Build: `cargo build --release` (workspace profile: `lto = "thin"`,
   `codegen-units = 1`). Same binary for both runs; commit recorded.
2. Host pinning per `HOST-PINNING.md` (governor, THP mode, background-load
   avoidance window — the hourly sys-check timer runs on the hour; start
   runs at :10 or later).
3. Runs: `alloc-bench run --rounds 9 --ops 1000000 --seed 0xDA7AB1A5
   --st-only` for the ST pass, then without `--st-only` for the full pass.
   Run A and run B back-to-back per host.
4. Estimator: minimum per-op ns across measured rounds (warmup round 0
   excluded). Schedule: frozen SplitMix64, seed as above; interleaving
   order: registry order, all rounds.
5. Ingest: each run's iai output through bench-hub into separate
   results dirs; `bench-hub compare` with `--floor 3.0`.
6. Metrics gated: `per_op_ns` only. RSS/TLB/counters are NOT part of G0
   (they arrive with S1.02's counter harness).

## What G0 does NOT claim

- Nothing about allocator ranking. System allocator only; competitors are
  measured later through this same harness (S1.06 baselines).
- Nothing about absolute numbers across hosts.
- Workloads marked `TODO` (barnes_hut, malloc_large, sh6/sh8, cache_thrash,
  thread_churn, serde_churn) are out of scope until implemented; the
  registry lists them so coverage is explicit.

## Known tail caveats (declared, not discovered later)

- MT workloads: thread spawn/join and channel costs are inside the timed
  window (constant across allocators; budgets make them negligible).
- Handoffs to peers that already exited are freed by the sender
  (send-to-disconnected returns the message); steady state dominates.
- Free-all at slot-array teardown happens after the op budget; per-op cost
  is alloc+ eventual free, matching larson's pair semantics.

## Acceptance / failure

- PASS on both hosts → G0 unlocked; S1.02+ may start.
- FAIL on any workload → G0 stays locked; harness fix; this file gets a
  dated addendum explaining the change; re-run. No gate downstream of G0
  starts (roadmap §7).
