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

## What each fix on the way here was worth (the campaign found them)

1. Metadata self-allocation re-entrancy (ADR-0012): segfault -> MetaVec.
2. `StaticBase` single-claim -> bump (metadata and heap compete for the base).
3. Eager span return on empty -> pooling: churn 770 -> 45 ns/op.
4. Registry slot recycling (`dead_sids`): spans 31,500 -> 164 after 400k
   ops, combined-run churn 9,547 -> 105 ns/op.
5. `Region` provenance (`NonNull` carried, `with_addr` everywhere):
   miri noalloc UB -> clean.
