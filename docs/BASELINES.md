# BASELINES — S1.06 first allocator-vs-allocator campaign

Status: RECORDED 2026-12-17 · Host: workstation, pinned 2-5 · ST-only ·
min-of-5 per round, min across 3 interleaved rounds · seed `0xDA7AB1A5`

## ns/op (lower is better)

| workload | glibc | alloc-st | mimalloc |
|---|---|---|---|
| churn_st | 18 | 104 | 30 |
| larson_t1 | 34 | 177 | 31 |
| serde_churn | 83 | 244 | 62 |
| sh6bench | 82 | 115 | 66 |
| vec_matrix | 82 | 115 | 82 |

alloc-st vs mimalloc: ~2.9x slower geomean (G1 requires >= 1.05x FASTER;
this is the gap the Phase-1 optimization work exists to close, in the
open, with the harness certified).
alloc-st vs glibc: ~2.9-5.2x slower per row.

## Honest caveats

- alloc-st v0 has no inline fast path, no typed size resolution, no
  per-thread anything, and pools spans conservatively; mimalloc is a
  decade-tuned C production allocator and glibc is the distro default.
  This table is the starting line, not a verdict.
- Single host, load-varying desktop: cross-variant ordering is stable
  across rounds, absolute numbers are not comparable to other machines.
- The st harness runs `--st-only` by contract (single-threaded
  allocator); MT rows are meaningless for it and excluded.

## G1 optimization rounds (workstation, same pinned conditions)

| workload | mimalloc | alloc-st v0 | **opt1** (O(1) free + class_for + meta routing) |
|---|---|---|---|
| churn_st | 30 | 104 | **39** |
| larson_t1 | 31 | 177 | **80** |
| serde_churn | 62 | 244 | **93** |
| sh6bench | 66 | 115 | **72** |
| vec_matrix | 82 | 115 | **116** |
| **geomean vs mimalloc** | — | ~2.9× slower | **~1.6× slower** |

opt1 changes: O(1) span resolution (meta-carried sid), O(1) class_for
(band arithmetic), span pooling, registry recycling, mutex-free dealloc
routing via meta owner tag.

Remaining levers (profiled next round): freelist-head caching in
ClassState (2 of 4 meta round-trips per pop remain), inline alloc path,
per-call-constant teardown (S1.12).

## Round 2 (head_cache): ATTEMPTED AND REVERTED (2026-12-16)

The freelist-head cache (heap-side head, meta written lazily) broke
cross-span coherence: frees to non-current spans wrote meta heads while
allocs popped the cache — divergent chains over the same slots, 5.2 GB
RSS blowup in the mixed campaign (diagnosed via suite_peak_rss_kb, the
new counter earning its keep immediately). Reverted to the v0 meta-head
protocol. A correct cache design needs heap-side heads for ALL spans of
a class (span-id-keyed), not just the current one — that is S1.12-scale
work, not a patch. Round 2 closed with no measurement claims (machine
load variance ±40% made the day's numbers unusable; per PRE-REG v7 the
comparisons wait for canary-gated pairs).

## HOST CHANGE amendment (2026-12-31, pre-registered before v1.2 numbers)

The workstation cannot deliver the protocol's own ≤2% canary floor: 12+
voided windows over 4 days (co-tenant desktop load 17–54, evidenced in
results/v12/run.log VOID lines). v1.2 moves to **hosting01** (R730, 32t,
server load profile), pinned to cores 24–27. All v1.2 numbers are
hosting01 numbers; the workstation's three reproducible st.iai passes
(churn 238–243, larson 107–110, serde 111–113) remain valid
engine-consistency evidence but are not the BASELINES row. The protocol
(the canary floor, seed, rounds) is unchanged — only the host.

## What each fix on the way here was worth (the campaign found them)

1. Metadata self-allocation re-entrancy (ADR-0012): segfault -> MetaVec.
2. `StaticBase` single-claim -> bump (metadata and heap compete for the base).
3. Eager span return on empty -> pooling: churn 770 -> 45 ns/op.
4. Registry slot recycling (`dead_sids`): spans 31,500 -> 164 after 400k
   ops, combined-run churn 9,547 -> 105 ns/op.
5. `Region` provenance (`NonNull` carried, `with_addr` everywhere):
   miri noalloc UB -> clean.

## v1.2 voided window (2026-12-23) — discarded, do not cite

One supervisor attempt produced both variant files but VOIDED at the
B->C bracket (2.45% calibration drift vs the 2.0% floor) and was then
found to be **instrumentation-contaminated**: `global-st` still implied
`alloc-st/diag-ring`, so the alloc-st variant carried the heads-write
ring + shadow-ownership hooks on every hot path. The resulting numbers
(st ≈ 2.8x geomean vs mimalloc on common workloads) measure the probes,
not the ADR-0013 engine, and are discarded.

Fix (2026-12-25): `diag-ring` is now an explicit opt-in (`alloc-st/diag-ring`
behind alloc-bench's own `diag-ring` feature); measurement builds are
clean. The kill criterion still needs two canary-gated CLEAN windows.

## v1.2 window 1 (2026-12-26) — valid pair, orientation

First canary-gated CLEAN pair (diag-ring contamination removed; brackets:
A→B 0.17%, B→C 0.11%, C→D 0.77%, all ≤ 2.0% floor). Analysis per
docs/ANALYSIS-SPEC.md; artifacts in results/v12/win1/ (+ MANIFEST.md).

| workload | alloc-st | mimalloc | ratio |
|---|---|---|---|
| churn_st | 243 | 30 | 8.10x |
| vec_matrix | 147 | 148 | 0.99x |
| larson_t1 | 110 | 32 | 3.44x |
| malloc_large | 1760664 | 472351 | 3.73x |
| sh6bench | 87 | 71 | 1.23x |
| serde_churn | 111 | 61 | 1.82x |

Geomean **2.47x**; bootstrap 95% CI (workload resample, 10k) **[1.42x, 4.50x]**.
Per the pre-registered rule the kill criterion reads from the SECOND
window; window 1 is pivot-indicated (entire CI above 1.30x) pending
confirmation. Notable: churn_st regressed vs the opt1 baseline (39) —
hypothesis: retire-on-empty + re-carve chain rebuild under churn (the
ADR-0013 lifecycle), to be tested after the decision, not before.
