# STATE.md — durable session state (plan ledger)

Rewritten each session; `scripts/session-brief.sh` prints it. Format:
task | status | evidence | next.

| Task | Status | Evidence | Next |
|---|---|---|---|
| G0 measurement protocol | STAMPED | CAMPAIGN-G0.md | timers accumulate |
| G1 fork decision | BLOCKED | v1.2 campaign running (results/v12/run.log) | valid pair → BASELINES v1.2 → kill-criterion call |
| ADR-0013 engine | IMPLEMENTED + VERIFIED | 08504d9, kani K1-K7, miri per-test 10/10 | measured by v1.2 |
| ADR-0015 dedicated chain | IMPLEMENTED + CI-VERIFIED | f952fd2, tier-A matrix green | loom model queued |
| Defect #7 (sync gate leak) | CLOSED | 2eec5a7 | post-fix proof recorded |
| Defect #8 (cross-listing) | CLOSED | 67213ed; heals 608844 → 0 | generation handles queued (#2/#3) |
| ADR-0014 (MQ livelock) | CLOSED | 2abb983; migration to ds-mpmc queued (#39) | strangler plan |
| Coverage debt | FILED (red by policy) | 85.76% vs 90; ROADMAP §12 pass-4 targets | dealloc-path failpoints (#15) |
| Expansion survey II | LEDGERED | docs/EXPANSION-LEDGER.md | execute by state |
| CI matrix | 14/15 green | afd7b83-era; coverage the only red | nightly aggregate (#58) |
