# ADR-0016: the pivot branch (pre-drafted)

Status: DRAFT (2026-12-23) · Fires only if ADR-0013's kill criterion
fails: BASELINES v1.2 geomean > 1.3× vs mimalloc after two canary-gated
windows.

## Context

The G1 fork is binary and its failure branch was registered but not
designed. Deciding the pivot under pressure, after a failed measurement,
is how roadmaps lose their honesty. This ADR pre-drafts the branch so the
decision is a fill-in-the-number exercise.

## Decision if the kill criterion fires

alloc-st repositions as the **determinism + verification** allocator, not
the throughput allocator:

1. **Product framing**: replayable, verified allocation (the st_replay
   determinism tests and the kani/miri/failpoint suite are the moat;
   throughput is parity-aspirational, not the claim).
2. **Consumers**: trade-tester (deterministic market simulation), any
   service needing reproducible memory behavior, wasm targets (where the
   competition is weaker: lol_alloc is O(free-list) and not threaded).
3. **alloc-mt keeps its own performance story**, decoupled: its cores may
   wrap incumbents (mimalloc) behind the verified front-end if needed,
   per the §8 matrix's per-axis honesty.
4. **The §8 replacement matrix re-scopes to axes with evidence**: wasm
   (G3b), hardened parity (G4), determinism (unique) come before the
   ST-throughput axis.
5. **The roadmap's S1.10–S1.16 optimization continues only if the v1.2
   numbers are within tuning distance** (say ≤2×); beyond that, the
   optimization budget moves to the determinism product's surfaces.

## Consequences

- The G1 gate remains measured and honest either way; the pivot does not
  stop the campaign, it changes what a "pass" means downstream.
- No work is discarded: determinism, verification, and the MT front-end
  are all already built.
- The ADR-0013 decision record's kill criterion is honored exactly as
  registered (no post-hoc threshold adjustment).

## What must be true for this ADR to fire
- Two canary-gated v1.2 windows with geomean > 1.3× (numbers recorded in
  BASELINES.md with artifact provenance).
