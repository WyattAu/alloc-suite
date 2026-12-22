# CI gate accounting

Scope: last 30 completed CI runs of `.github/workflows/ci.yml` (2026-12-19 → 2026-12-22, `gh run list`/`gh run view --json jobs`), 2 of them cancelled mid-flight. Wall time = job duration (`startedAt`→`completedAt`) averaged over runs where the job actually ran. "Real-failure yield" counts runs whose failure was a code/lint/test/UB defect; coverage-threshold exits, the missing-`Cargo.lock` failures (check, vet) and one miri isolation-flag misconfiguration are excluded.

| job | avg wall | real-failure yield | recommendation |
|---|---|---|---|
| quality / check | 20s | 1/28 | keep on push |
| quality / test | 35s | 4/28 | keep on push |
| quality / clippy | 20s | 16/28 | keep on push |
| quality / coverage | 91s | 0/28 (28/28 red on policy threshold, 80–85% vs required) | drop from push |
| quality / miri | 949s (~16m) | 8/24 (7× the same alloc-st dealloc-layout UB, 1× rng seed test) | keep on push |
| quality / kani | 36s | 0/28 | keep on push (cheap, A3 proof gate) |
| loom-mt | 216s | 1/24 | move to nightly |
| quality / machete | 46s | 0/28 | move to nightly |
| quality / deny | 119s | 0/28 | move to nightly |
| quality / vet | 95s | 0/28 (1 failure: missing Cargo.lock + unvetted crates) | move to nightly |
| quality / layer | 8s | 0/30 | keep on push (trivial cost) |
| quality / semver | 253s | 0/25 | move to nightly |
| quality / feature-compat | 7s | 0/29 | keep on push (trivial cost) |
| quality / features-matrix | 34s | 2/28 | keep on push |
| quality / fmt | 8s | 0/30 | keep on push |

## Verdict

Coverage is the only pure-noise gate: 28/28 failures were the policy threshold with the suite green, so it belongs off push (or nightly with a realistic threshold). Miri costs ~half of all runner-minutes (~32 min/run total) but is the only gate that caught UB in the allocator, so it earns its keep. Clippy/check/test carry the real-failure yield; semver, deny, vet, machete and loom-mt are green-but-guarding (~12 min/run combined) and should run nightly instead.
