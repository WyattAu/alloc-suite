# PRE-REG S2.06 — MT scaling campaign (pre-registered 2026-12-23, BEFORE implementation)

Registration-before-measurement, per the program's own doctrine (ADR-0000).
Amendments require a dated note; changing a gate after seeing data voids it.

## Claim under test
alloc-mt sustains ≥90% scaling efficiency to T=16 threads (G2's supporting
evidence), and its remote-free design beats mimalloc's MT geomean at
T∈{2,4,16,32} by ≥1.05× (G2 itself).

## Host and admission tiers (ADR-0008)
- T ∈ {2, 4}: **hosting01** (32t/39G; workstation only if hosting01 is down, flagged).
- T ∈ {16, 32}: **hosting01 only** (workstation is 6-core; T=16 there is oversubscription, not scaling).
- Admission: the machine must pass the calibration canary (drift ≤2%) before AND after each point; else the point is VOID and retried.
- Guest quiesce: KVM guests on hosting01 must be frozen (documented schedule) or the run is flagged load-context.

## Workloads and protocol
- larson (server-replica churn) and mstress tiers from the suite, ops fixed per PRE-REG v7 defaults, seed `0xDA7AB1A5`, min-of-3 interleaved rounds per point.
- Variants: alloc-mt, mimalloc, glibc. Same harness, same seed.
- Threads pinned to distinct cores; no oversubscription.

## Metrics
- Primary: ns/op per (variant, T), geomean over workloads.
- Secondary: p99.9 latency, peak RSS (`suite_peak_rss_kb`).
- Scaling efficiency: `speedup(T) / T` against the T=1 baseline of the SAME variant.

## Gates
- **G2**: alloc-mt geomean ≤ mimalloc geomean at every T (with ≥1.05× margin at T≥4).
- **Efficiency**: ≥90% at T=16.
- **RSS**: ±5% vs mimalloc at equal T.

## Kill / pivot (registered now)
If G2 fails at T≥4 but efficiency passes: alloc-mt re-scopes as the
determinism + correctness MT product (ADR-0016's branch). If efficiency
fails: the remote-free design is the first suspect (documented per-point
retrospective required before redesign).

## Evidence storage
Raw iai + json artifacts committed under results/s206/ with the BASELINES
manifest rule (every number links to its artifact hash).
