# G0 campaign log — hosting01 + workstation, 2026-12-15/16

**G0: STAMPED 2026-12-16** (PRE-REG v6/v7 conditions met: ST designated rows on the
workstation at 0.00% behind a 1.17% canary; MT designated rows on hosting01 at
0.00–2.2% across five campaigns). Claims downstream of G0 are now unlocked per
ADR-0000; the noise-map and tier assignments (ADR-0008) stay in force.

Contract: docs/PRE-REG-G0.md (registered, amended v2→v7 in-flight — every
amendment dated and motivated by a failing measurement, none silent).


## Evidence table

| Campaign | Host | Pass | Calibration | Compare (designated) | Verdict |
|---|---|---|---|---|---|
| v1 (cf00588) | host01 | MT | none | 9/9 rows 0.00–1.59% | PASS (pre-canary; stands, see v3) |
| v1 | host01 | ST | none | cross-invocation churn +24%, larson +23%; vec_matrix below resolution | FAIL → v2 amendment |
| v2 (f9380f2) | host01 | ST | none | pinned 8-11: 0 regressions, both pairs | PASS (provisional) |
| v2 | host01 | MT | none | ST-in-MT rows +8/+13.5% | FAIL for non-designated rows → v3 amendment |
| v3 (c00c3df) | host01 | MT | none | 6/6 designated: 0.00–1.96%, both pairs | **PASS — MT evidence complete** |
| v3 | host01 | ST | none | sta +4.4–7.4% REGRESS; stb 0.00% | FAIL (bidirectional) |
| v3b | host01 | ST | 10s settle | sta clean; stb +4/+5/+14% | FAIL — falsifies thermal theory |
| v4 (1f6c2c9) | host01 | ST | canary | **canary drift 18.6% / 8.4% → VOID ×2** | VOID — interference measured |
| v4b (9f67043) | host01 | ST | canary + wait_quiet | quiet-check passed, then **43.06% drift → VOID** | VOID — minute-scale stability does not predict the pair |
| v4c | host01 | ST | nightly timer 04:00 GMT | scheduled, Persistent=true, canary-gated | pending first trigger (same night) |
| n1 | host01 | ST | nightly #1 (04:00) | failed fast: git ownership (systemd has no HOME → global gitconfig ignored) | env bug, not noise — fixed by `git -c safe.directory` in script |
| n1 | workstation | ST+MT | nightly #1 (04:10) | wait_quiet exhausted 20×30s: no quiet window (operator's own agent session was the load) | VOID by design → 3 daily attempts scheduled (06:00/12:00/17:30) |
| m1 | host01 | ST | manual 05:00, fixed script | quiet windows found before each run; pair drift **7.61%** → VOID | VOID #3 — tenant noise persists at 05:00; ADR decision on tiered hosts at 5 attempts (pre-declared) |
| n2 | workstation | ST+MT | nightly 06:00 (v4 script) | wait_quiet exhausted: opencode's own miri/kani runs saturated the machine | VOID by design — canary refused to measure through self-induced load; 12:00/17:30 attempts follow |
| s1 | workstation | ST | 12:00 timer attempt | canary 813.4M/822.9M = **1.17%** ≤ 2%; designated rows churn_st/larson_t1/vec_matrix all **0.00%** | **PASS → G0 STAMPED** (MT rows: host01 v3 banked; ws T≤2 admissible per v7) |
| s2 | workstation | ST | 12:00, post-stamp (O(1) free path landed) | canary 1.17%; banked for the next allocator-vs-allocator campaign | evidence banked — first post-stamp baseline refresh |
| — | both | doctrine | **ADR-0008 ratified**: tiered hosts (workstation = ST-truth ×3/day; host01 = MT + noise-map); PRE-REG v6 gate redefinition | G0 evidence now collects nightly, unblocked |
| — | both | doctrine | **ADR-0009 ratified**: S1.04 rig before alloc-st; soaks start when subject exists | S1.04 executed same day (kani K1–K5, miri, proptest p1–p3, loom scaffold) |
| v4 | workstation | all | canary | not run: load 8.84 (>1 floor) | pending nightly timer (`g0-ws.timer`, 04:10 local, installed 2026-12-15, ST+MT passes) |

## Findings (in order of discovery)

1. MT workloads reproduce at 0.00–2.2% on hosting01 even with ambient
   tenant load — thread amortization absorbs bursts. MT evidence: done.
2. ST microbenchmarks on hosting01 swing 28↔32 ns/op (±14%) with the
   machine state; taskset pinning stabilized within-invocation but not
   across invocations; a 10s settle falsified the thermal explanation.
3. The calibration canary measured the interference directly: 18.6% and
   8.4% pure-compute drift across run pairs on hosting01. hosting01 ST
   evidence requires a quiet window — now mechanically enforced.

## Pending for G0 PASS

- host01 ST: nightly timer (fixed script) accumulates nightly evidence;
  at 5 VOID nights total → ADR decision: tiered-host evidence
  (host01 = MT-only, workstation = ST+MT) or rented quiet host.
- workstation: 3 daily canary-gated attempts (06:00/12:00/17:30).
- G0 stamps when designated-pass compares pass ±3% behind ≤2% canary
  drift on both hosts. MT evidence stands (v3).

## v4b finding (recorded before the nightly attempt)

wait_quiet found a stable window (two consecutive calibrations ≤2%) and
the pair still VOIDed at 43.06% — minute-scale stability carries no
information about the next two minutes on a tenant-shared host during
active hours. Quiet hours are the fix; the timer makes them a property
of the fleet instead of a memory test for the operator.

## S1.06 first allocator-vs-allocator campaign (2026-12-16)

Through the now-certified harness, ST-only, pinned 2-5, 3 interleaved
rounds, min-of-5 per round:

| workload | glibc ns/op | mimalloc ns/op |
|---|---|---|
| churn_st | 19 | 30 |
| larson_t1 | 37 | 32 |
| serde_churn | 89 | 67 |
| sh6bench | 103 | 90 |
| vec_matrix | 85 | 85 |

alloc-st as global allocator: **SEGFAULT** — metadata self-allocation
re-entrancy (ADR-0012: StAlloc's bookkeeping Vecs allocate through the
global allocator, i.e. through itself, and a Vec grow mid-mutation
corrupts state). No alloc-st numbers are claimed until MetaVec lands.

## Numbers worth keeping (glibc, hosting01, pinned, min-of-9, v3)

| Workload | ns/op |
|---|---|
| larson_t2 | 87–88 |
| larson_t4 | 44–45 |
| xmalloc_t2 | 51–52 |
| xmalloc_t4 | 25–26 |
| mstress_t2 | 115–116 |
| mstress_t4 | 58 |
| churn_st | 27–32 (machine-state dependent) |
| larson_t1 | 68–75 (machine-state dependent) |
| vec_matrix | 112–124 (machine-state dependent) |

Raw records: bench-hub estate.data JSON under results dirs (kept out of
git; envelope kind validated by bench-hub ingest).
