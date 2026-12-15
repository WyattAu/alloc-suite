# G0 campaign log — hosting01 + workstation, 2026-12-15

Contract: docs/PRE-REG-G0.md (registered, amended v2→v4 in-flight — every
amendment dated and motivated by a failing measurement, none silent).
Gate verdict as of this log: **G0 LOCKED** — evidence partial.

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

- host01 ST pass: nightly systemd timer `g0-st.timer` (04:00 GMT,
  Persistent) fires the canary-gated campaign autonomously; a VOID night
  retries the next night by construction.
- workstation full campaign at load < 1 (canary-gated).

## v4b finding (recorded before the nightly attempt)

wait_quiet found a stable window (two consecutive calibrations ≤2%) and
the pair still VOIDed at 43.06% — minute-scale stability carries no
information about the next two minutes on a tenant-shared host during
active hours. Quiet hours are the fix; the timer makes them a property
of the fleet instead of a memory test for the operator.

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
