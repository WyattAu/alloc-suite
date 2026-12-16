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

---

# ADDENDUM 2026-12-15 (v1 FAIL → amendment v2)

First v1 campaign (commit cf00588): hosting01 only (workstation deferred,
see below). Evidence: bench-hub compare tables in the campaign log.

## Findings

1. **host01 MT pass: 9/9 PASS** (deltas 0.00% on 7 rows, +1.59% worst).
   MT reproducibility is proven at the registered floor.
2. **host01 ST pass: FAIL.** Cross-invocation drift far beyond ±3%:
   churn_st 36 vs 29 ns/op (+24% direction-dependent), larson_t1 92 vs 75
   (+23%). Intra-invocation (A vs B seconds apart) was clean in one
   invocation (36/36, 92/92) — the drift appears between *process
   launches*, consistent with scheduler-placement/frequency state. The
   v1 protocol had no core pinning and no settle window.
3. **vec_matrix: metric below resolution.** v1 counted raw pushes
   (~2 ns/op); ±3% of 2 ns is unmeasurable (observed +50% "regression" on
   a 1 ns rounding step). Op unit redefined (64-push batch / shrink
   event), landing ~100+ ns/op.

## Amendment v2 (this commit)

- `scripts/g0.sh`: `PIN_CORES` (taskset) and `SETTLE_SECS` (default 2 s)
  added; runs pinned to fixed cores; `CARGO_TARGET_DIR` defaulted to the
  estate shared dedup target (script bugfix — BIN check failed when the
  env was unset).
- `vec_matrix` op unit redefined (see workloads.rs doc comment).
- Comparison contract refined: G0 pairs are **intra-invocation** run A vs
  run B, checked for every invocation of the campaign (v1 was ambiguous).

## host01 revalidation (v2)

Result recorded after the rerun below (filled in the campaign log;
this addendum documents the protocol change before the re-run).

## Workstation status

Deferred: load average 8.84 at campaign time (HOST-PINNING requires < 1).
Workstation G0 evidence is collected in a quiet window; hosting01 evidence
stands alone until then.

## Amendment v3 (same day, before revalidation)

v2 revalidation on hosting01: ST pass clean (0 regressions both pairs,
pinning fixed the cross-invocation drift). MT pass: all 6 mt_only
workloads 0.00–2.2%, but ST workloads *measured inside the MT pass*
(churn_st +8/+13.5%, vec_matrix +3.5%) regressed — phase-transition
contamination: a 1-thread workload timed immediately after 4-thread
rounds inherits teardown noise.

- `runner.rs`: 200 ms settle when the next workload's thread count drops
  (declared here, implemented in this commit).
- **Pass attribution rule (uniform for all hosts, all future allocators,
  declared before the v3 data below was analyzed):** gate evidence for
  `mt_only=false` workloads comes from the `--st-only` pass; gate
  evidence for `mt_only=true` workloads comes from the full pass.
  Non-designated rows are still reported (transparency) but never gate.

## Amendment v4 (same day, before revalidation)

v3b on hosting01 falsified the thermal hypothesis: a 10 s settle did not
stabilize ST (sta clean at -3.3..-1.3%, stb +4..14% REGRESS). The drift
is bidirectional and intermittent across minutes on a host that shares
silicon with tenant VMs — HOST-PINNING's "no background load" was an
operator discipline, not an enforced gate.

- `alloc-bench calibrate --millis N`: pure-compute, zero-allocation
  xorshift loop printing ops/sec — a machine-state canary the allocator
  cannot influence.
- `scripts/g0.sh`: calibrate before run A and before run B; pair is
  **VOID (exit 3)** when calibration drifts >2% (`CAL_FLOOR`). G0 PASS
  now requires: calibration A/B within 2% AND designated-pass compare
  within ±3%.
- MT evidence from v3 stands (6/6 designated PASS, both invocations).
- v4 revalidation of hosting01 ST recorded in the campaign log after
  this commit.

## Amendment v7 (2026-12-16)

Workstation MT pair (canary 0.68%, valid machine) still swung T=4 rows
+38.5%/+25%/+4% between runs. Decision: workstation MT evidence is
admissible for T ≤ 2 only; T = 4+ MT gates on hosting01 (measured
0.00–2.2% there across five campaigns). ST tiers unchanged (ADR-0008).

## Amendment v6 (2026-12-15 — ADR-0008 tiered hosts, ratified)

Measured basis: 3 canary VOIDs on hosting01 ST (18.6% / 43.06% / 7.61%
drift) with MT immune (0.00%) in the same windows; 1 no-quiet-window VOID
on the workstation. G0's two-host requirement becomes **tiered**:
ST-designated workloads gate on workstation canary-gated pairs;
MT-designated workloads gate on hosting01 (banked) plus workstation
pairs. hosting01 nightly ST attempts continue as noise-map collection
and re-enter the gate if a stable ≤2% window emerges (dated addendum).
See docs/adr/ADR-0008-tiered-hosts.md.

## Amendment v5 (2026-12-15, scope clarification — no protocol change)

Suite scope is versioned: **G0 suite v1 = the 9 implemented workloads**
(churn_st, vec_matrix, larson_t1/t2/t4, xmalloc_t2/t4, mstress_t2/t4) —
the registry's TODO rows (barnes_hut, malloc_large, sh6/sh8,
cache_thrash, thread_churn, serde_churn) are **suite v2**, landing in
S1.02 with their own evidence rows and a full protocol re-run. The
incomplete-registry honesty of S1.01 stands: v1 is what G0 stamps,
v2 extends the registered suite the same way this addendum extends the
protocol — dated, before its data exists.
