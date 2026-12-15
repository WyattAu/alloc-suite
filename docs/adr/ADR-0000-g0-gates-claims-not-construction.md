# ADR-0000: G0 gates measurement claims, not substrate construction

Status: DECIDED (2026-12-15) · Deciders: wyatt · Scope: alloc-suite program

## Context

Roadmap §7 states G0's lock as "nothing downstream starts": no crate work
begins until the bench harness proves run-to-run reproducibility (±3%) on
two hosts. The first campaign (docs/CAMPAIGN-G0.md) showed the lock is
real but partially machine-bound: hosting01 MT evidence passed outright,
while hosting01 ST and workstation evidence are gated on quiet windows.
Tenant VMs on the R730 and operator desktop load make those windows
unpredictable at minute scale; the fleet now collects them autonomously
(nightly `g0-st.timer` on hosting01, `g0-ws.timer` on the workstation,
both canary-VOID-aware).

Holding *all* crate work until machine state cooperates would idle the
program for days on evidence that is already mechanized.

## Decision

G0 gates **measurement claims**, not **construction**:

1. Allowed during lock: alloc-core substrate engineering — traits, const
   tables, span/super-page metadata arithmetic, invariant tables, model
   tests, proofs (Lean/kani/loom). All of it is claims-free by nature:
   it asserts logical properties, not performance.
2. Still forbidden during lock: any performance comparison between the
   suite and any incumbent; any published number; any sprint whose exit
   gate is a bench delta (G1 and later). Those wait for the G0 stamp.
3. Every artifact produced under lock carries no performance claims in
   docs or README (SPEC-CORE honesty; io-lanes build-only labeling rule
   applied by analogy as claims-only labeling).
4. When G0 stamps, claims unlock retroactively: numbers already banked
   (hosting01 MT baselines) become citable.

## Consequences

- alloc-core v0 (S1.03 substrate) proceeds immediately.
- The invariant table is built from day one under the omni-heap pattern,
  so the Lean/kani workloads queued for S1.04+ have a subject.
- If a nightly ST campaign never reaches the floor, the fallback is an
  explicit tiered-host decision (ADR), not a silent floor dilution.
- Roadmap §7 wording unchanged; this ADR is the authoritative
  interpretation of the lock.
