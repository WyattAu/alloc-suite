# G1 DECISION — the ADR-0013 kill criterion

Pre-registered rule: docs/ANALYSIS-SPEC.md. Kill criterion: BASELINES
geomean ≤ 1.30× vs mimalloc across two canary-gated windows, else the
pivot (ADR-0016) fires. This record is filled per window; the decision
section is completed only when window 2 lands.

## Window 1 (2026-12-26) — valid pair, orientation
- Brackets: A→B 0.17%, B→C 0.11%, C→D 0.77% (floor 2.0%)
- Artifacts: results/v12/win1/ (+ MANIFEST.md)
- Geomean: **2.47x**, bootstrap 95% CI **[1.42x, 4.50x]** (workload resample)
- Reading: entire CI above 1.30x → pivot-indicated (spec: criterion reads
  from window 2)

## Window 2 — PENDING
- Brackets: _pending_
- Artifacts: _pending_
- Geomean / CI: _pending_

## Decision
_pending window 2_

Rule recap (registered before the numbers):
- R ≤ 1.30 and CI-upper ≤ 1.45 → continue S1.10–S1.15 optimization.
- R > 1.30 and CI-lower > 1.15 → **ADR-0016 pivot fires**.
- CI straddles → one more window; still straddling → pivot by default.

## Consequences either way (pre-drafted in ADR-0016)
- Continue: churn regression hypothesis (retire-on-empty + re-carve) is
  the first optimization unit; then S1.10 free lists.
- Pivot: alloc-st repositions as determinism+verification product;
  alloc-mt keeps its own performance story; §8 re-scopes to
  evidence-bearing axes (wasm, hardened parity, determinism).
