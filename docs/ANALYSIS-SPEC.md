# ANALYSIS SPEC — how campaign numbers become a decision

Pre-registered 2026-12-23, BEFORE the v1.2 numbers exist (survey IV C#26).
The run protocol is already registered (PRE-REG-G0 v7, BASELINES);
this spec governs the *analysis* so the kill-criterion call cannot be
p-hacked after the fact.

## Inputs
Two canary-gated windows, each producing per-workload ns/op for the
variants (st, mimalloc). Window validity is the campaign script's
decision (canary drift ≤2% at every bracket); analysis never re-judges it.

## Estimator
- Per workload: ratio r_w = min(st_w) / min(mi_w) over the rounds of a window.
- Geomean R = exp(mean(ln r_w)) over the workloads present in BOTH variants.
- The kill criterion reads R from the SECOND valid window; the first is
  orientation. (One number decides; two windows bound the noise.)

## Uncertainty
Bootstrap over the per-round samples (B = 10,000 resamples of the
workload×round table, percentile CI 95%) on R. Report R with its CI.
Decision rule, registered:
- R ≤ 1.30 with CI-upper ≤ 1.45 → continue optimization (the ADR-0013
  kill criterion passes).
- R > 1.30 with CI-lower > 1.15 → the pivot branch (ADR-0016) fires.
- Otherwise (CI straddles the boundary) → VOID; one more window; if it
  still straddles, the pivot fires by default (do not keep collecting
  until the number is friendly).

## Minimum detectable effect
With 15 workloads × 3 rounds, the paired-window design detects ~10%
geomean shifts at 95%/80% power; effects below that are reported as
"indistinguishable at this precision", never as pass/fail.

## What is NOT allowed
- Dropping workloads post hoc (all workloads present in both variants count).
- Re-running until a favorable window (the two-window rule exists for this).
- Comparing across different commit sets without recording both manifests.
- Reading RSS or latency as confirmations of the throughput claim (each
  metric answers its own question).

## Outputs
`results/v12/MANIFEST.md` (provenance), the BASELINES v1.2 row, and a
`docs/G1-DECISION.md` recording R, CI, windows, and the call.
