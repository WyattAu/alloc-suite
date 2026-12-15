# alloc-suite

The WyattAu allocator suite: a family of crates intended to replace the
general-purpose allocator ecosystem per-axis, with measurement and proof
discipline as the product. Parent repo; alloc-kit adopts the suite's
cores at 1.0 (S5.12).

## Crates (planned)

alloc-core · alloc-bench · alloc-st · alloc-mt · alloc-numa ·
alloc-secure · alloc-c · alloc-arena · alloc-wasm · alloc-prof

alloc-kit remains the counting/budget layer and the suite's first
dependent. Dogfooded substrate: bench-kit, bench-hub, conformance-kit,
chaos-kit, ds-kit, atomic-write-kit, clawdius-core datafmt,
OmniLean-template, executor-kit wasm doctrine, os-core omni-heap
invariant-table pattern.

## Start here

- docs/ROADMAP-5Y.md — the 110-sprint roadmap, gates, replacement matrix,
  claim bounds, and the rigor methodology (§11).
- Status: seed phase (DRAFT v2, 2026-12-15). License: Apache-2.0 (to be
  declared in the workspace Cargo.toml when crates land; tier-A lint
  posture mirroring alloc-kit, with a controlled unsafe-seam budget).
