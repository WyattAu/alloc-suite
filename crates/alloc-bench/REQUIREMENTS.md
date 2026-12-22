# alloc-bench — requirements and verification ledger

Pre-registered benchmark harness. Its correctness is the trustworthiness
of every number the program decides on.

## REQ-BENCH-001 — deterministic schedules
- Given a seed, the workload op sequence is identical across runs and
  machines (`SplitMix64`, frozen). Verified: st_replay determinism tests
  in alloc-st exercise the engine side; the harness's rng has unit tests
  (including the miri-caught overflow fix, 2026-12-19: profile-dependent
  test results are a test bug).

## REQ-BENCH-002 — the canary gate decides validity
- `calibrate` is a fixed pure-compute workload; a campaign window is
  valid only if drift between brackets is ≤ the registered floor (2%).
  This gate has voided many windows by design; it is the harness's most
  important feature.

## REQ-BENCH-003 — variants are mutually exclusive
- Exactly one `#[global_allocator]` per binary. Under `--all-features`
  `global-st` wins and mimalloc compiles out (CI compile gate); real
  measurement runs enable exactly one explicitly (protocol violation
  otherwise). The allocator install is `not(test)` (REQ-ST-005).

## REQ-BENCH-004 — results are protocol-shaped
- iai text lines (`workload metric value`) for bench-hub ingestion;
  the heap line reports superpages/spans and (since 2026-12-22) engine
  self-heal counters so a masked defect can never hide inside a number.

## Verification log
| date | tier | scope | result |
|---|---|---|---|
| 2026-12-17 | unit | 15/16 workloads execute their op budget | green |
| 2026-12-19 | miri | rng tests | **caught: u64 sum overflow under debug overflow checks** — wrapping fold; fixed |
| 2026-12-19 | unit | alloc-bench --all-features (global install gated not(test)) | 8/8 green |
| 2026-12-21 | integration | the global-st bench binary as the defect-#8 reproducer | crash → fixed (67213ed); heal counters now reported per run |
