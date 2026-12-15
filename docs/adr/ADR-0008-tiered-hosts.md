# ADR-0008: tiered-host measurement doctrine

Status: DECIDED (2026-12-15, ratified by operator same day) · Relates:
PRE-REG-G0 v6, ADR-0000, HOST-PINNING

## Context

Three canary-VOIDed ST campaigns on hosting01 (drifts measured: 18.6%,
43.06%, 7.61%) and one no-quiet-window VOID on the workstation. MT
evidence is interference-immune by measurement (0.00% deltas across
invocations on hosting01 while ST swung ±14–43% in the same windows).
The fleet now runs canary-gated nightly/multi-daily attempts
(`g0-st.timer` 04:00 GMT on hosting01; `g0-ws.timer` 06:00/12:00/17:30
on the workstation), and the calibration values in each attempt's
`cal_*.txt` accumulate into a free tenant-noise map.

## Decision

1. **Tiered evidence hosts.**
   - *ST-truth host:* the workstation (canary-gated, 3 daily attempts).
     All `mt_only = false` designated-pass evidence cites workstation
     provenance.
   - *MT host:* hosting01 (canary-gated nightly). All `mt_only = true`
     designated-pass evidence cites hosting01 provenance (already banked,
     v3).
   - Workstation MT evidence additionally gates MT workloads when present
     (two-host MT requirement preserved).
2. **host01 ST attempts continue** — reclassified as *noise-map
   collection*, not gate-blocking evidence. If the noise map reveals a
   stable quiet window (calibration drift ≤ 2% across a full pair), ST
   evidence from that window is admitted and the tier re-widens by dated
   addendum.
3. **G0 redefinition (v6):** G0 stamps when designated-pass compares pass
   ±3% behind ≤ 2% canary drift — ST pairs from the workstation, MT pairs
   from hosting01, MT additionally from the workstation where sampled.
4. Every ST claim names its host in the campaign log. Claims never cite
   a host tier their evidence did not come from.

## Consequences

- G0 is no longer hostage to hosting01 tenant bursts; evidence collection
  proceeds tonight on both tracks.
- The doctrine generalizes: all later gates (G1, G3a) inherit the tier
  assignment; a gate needing hardware tiers we lack ships build-only
  (io-lanes labeling rule).
- The noise map becomes standing ops data — it also informs soak
  scheduling for S3.04 (soaks want the same quiet windows).
- Single-ST-truth-host risk accepted and mitigated: HOST-PINNING records
  full provenance so the workstation is rebuildable from its record.
