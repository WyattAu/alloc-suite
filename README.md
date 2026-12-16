# alloc-suite

The WyattAu allocator suite: a family of crates intended to replace the
general-purpose allocator ecosystem per-axis, with measurement and proof
discipline as the product. Parent repo; alloc-kit adopts the suite's
cores at 1.0 (S5.12).

## Crates (planned)

| crate | status |
|---|---|
| alloc-bench | **v1 live** — 9 workloads, min-of-N interleaved runner, calibration canary, bench-hub iai emission |
| alloc-core | **v0 live** — class table, super-page geometry, meta addressing, invariant table I1–I10, base seam (static: safe; mmap: audited per ADR-0007); wasm32 both targets, **tests run under wasmtime** |
| alloc-st / alloc-mt / alloc-numa / alloc-secure / alloc-c / alloc-arena / alloc-wasm / alloc-prof | planned (roadmap) |

alloc-kit remains the counting/budget layer and the suite's first
dependent. Dogfooded substrate: bench-kit, bench-hub, conformance-kit,
chaos-kit, ds-kit, atomic-write-kit, clawdius-core datafmt,
OmniLean-template, executor-kit wasm doctrine, os-core omni-heap
invariant-table pattern.

## Start here

- docs/ROADMAP-5Y.md — 110-sprint roadmap, gates, replacement matrix,
  claim bounds, rigor methodology (§11), decision log (§12).
- docs/PRE-REG-G0.md — registered G0 protocol (amendments v2–v5 dated).
- docs/CAMPAIGN-G0.md — evidence log: MT PASS on hosting01; ST pending
  nightly canary-gated runs.
- Status: **G0 STAMPED 2026-12-16** (claims unlock); alloc-core/alloc-st/alloc-mt
  v0 substrates live. License: Apache-2.0.
