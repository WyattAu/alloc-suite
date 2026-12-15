# HOST-PINNING — measurement environment procedure

Applies to every alloc-suite measurement campaign. Deviation = invalid run.

## Workstation (CachyOS)

1. CPU governor: `cpupower frequency-set -g performance` (record current
   governor first; restore after campaign).
2. THP mode: record `cat /sys/kernel/mm/transparent_hugepage/enabled`
   (`madvise` expected). Do not change it mid-campaign; the mode is part of
   the record.
3. Background load: the estate runs sys-check hourly — start campaigns at
   :10 or later; confirm `uptime` load < 1.
4. Pin the binary (optional, note it): `taskset -c <cpus>`; do not mix
   pinned/unpinned runs in one campaign.

## hosting01 (R730, 32t/39G)

Same steps over ssh; build offloaded per estate rules (CARGO_TARGET_DIR via
shared dedup target on workstation, build there via git pull). Copy the
binary, not the build, to the measurement shell.

## Recording

Every campaign writes into its bench-hub record (estate.data envelope)
via the iai ingest, and the run log notes: host, kernel, governor, THP
mode, binary sha256, commit, seed, rounds, ops. Missing provenance =
run is void.

## Runtime discovery (alloc-suite does this itself at run start)

- alloc-bench records `Instant` timing only; no syscalls in the timed path.
- Future counter harness (S1.02) reads `/proc/self/status` VmHWM and perf
  counters between rounds, never during.
