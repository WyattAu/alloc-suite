# alloc-core — requirements and verification ledger

Substrate every allocator in the suite builds on: size-class geometry,
super-page addressing, the base seam, and the invariant table.

## REQ-CORE-001 — class resolution is total and O(1)
- `class_for(size, align)` returns `Some(c)` for every request a class
  can serve and `None` otherwise; never panics for any u64 input.
- `class_size(c)` is monotone; `class_for(..) == Some(c)` implies
  `class_size(c) >= size`.
- Verified: kani K1–K5 (src/verify.rs); exhaustive native proptest
  (survey III #8, queued); class table is provisional (ADR-0002 open).

## REQ-CORE-002 — addressing is invertible
- `superpage_base(a)`, `span_index(a)`, `meta_addr(a)`, and
  `meta_offset(idx)` agree: for any address in a reserved super-page,
  `superpage_base(a) + span_index(a)*SPAN_BYTES <= a` and the metadata
  span is never aliased by payload spans (I6).
- Verified: kani bounded; totality harness for near-MAX inputs queued
  (survey III #9).

## REQ-CORE-003 — the base seam is exactly two operations
- `reserve(bytes, align_log2) -> Region`, `release(Region)`; `decommit`
  is a documented no-op default (`Unsupported`) until implemented
  (survey IV A#4).
- Every returned `Region` carries provenance from the backing pointer
  (never `Region::new` on a fabricated address) and is either honored
  (start aligned, bytes sufficient) or released before erroring.

## REQ-CORE-004 — static base is a multi-claim bump
- Concurrent `reserve` calls never overlap (CAS cursor); `wrap` refuses
  an empty/short chunk; `release` is intentionally a no-op.

## Verification log
| date | tier | scope | result |
|---|---|---|---|
| 2026-12-15 | kani | K1–K5 class + geometry harnesses | VERIFICATION SUCCESSFUL (0.67.0) |
| 2026-12-19 | unit | base_seams: Region overflow, default decommit, StaticBase chunk/release/concurrent, mmap round-trip + alignment | green |
| 2026-12-22 | miri | mmap placement arithmetic under miri | green (partial-munmap modeling exempted with justification) |
| 2026-12-19 | kani | K5 placement (pure arithmetic) | VERIFICATION SUCCESSFUL |
