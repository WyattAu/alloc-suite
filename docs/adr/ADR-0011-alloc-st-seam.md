# ADR-0011: alloc-st's slot-freelist seam

Status: DECIDED (2026-12-15) · Amends: ADR-0007 (extends the seam budget
to a second crate) · Relates: ADR-0000, ADR-0010

## Context

ADR-0007 confined `unsafe` to alloc-core's base/mmap.rs (2 functions).
alloc-st (S1.09, built under ADR-0000) introduces the allocator's own
memory writes: the intrusive per-span free lists and the `SpanMeta`
transitions. These cannot exist without `unsafe` (writing into free
slots, reading the chain on pop), and they are the allocator's core —
exactly the surface ADR-0007's budget discipline was built to govern.

## Decision

1. **Second seam family, second crate.** alloc-st's `raw` module carries
   the slot-freelist seam. Budget (v0):
   | fn | op | safety argument |
   |---|---|---|
   | `pop_slot` | read head, read slot chain, write head, bump used | head/slot addresses inside a live span owned by the caller (current/available list membership is the contract) |
   | `push_slot` | write chain into freed slot, write head, drop used | slot being freed is caller-contracted live-in-span; freelist representation is the chain write itself |
   | `used_slots` / `state_of` / `meta_state_class_used` | meta reads | metadata span addresses (I6 bounds) |
   | `write_meta` | full 32 B meta write | carve/free transitions on allocator-owned spans; fresh memory zeroed per I10 |
   | `carve_span_freelist` | chain build into fresh span | writes land only in free slots of a freshly carved (zero-live) span |
2. **Lint mechanism** identical to ADR-0007: alloc-st `[lints.rust]`
   `unsafe_code = "allow"` justified here; crate root `#![deny(unsafe_code)]`;
   scoped `#[allow(unsafe_code)]` per function, each `unsafe` block with an
   adjacent `// SAFETY:` argument.
3. **Provenance discipline.** Freelist chains store slot indices
   (`u32`), not pointers — no integer-to-pointer casts anywhere; all
   dereferences go through computed span addresses from the registry.
   Miri therefore validates the entire engine without provenance
   escapes.
4. **Single-threaded contract.** `StAlloc` fast paths take `&mut self`;
   the `global` wrapper's `Sync` impl rests on the documented
   single-thread discipline, not locking (alloc-mt, S2, replaces it).
5. **GlobalAlloc null-on-error.** The wrapper maps `StError::Oom` to
   null per the `GlobalAlloc` contract; `StError` is crate-local to
   hold the estate MSRV (core AllocError stabilized at 1.100 > 1.85).

## Consequences

- The unsafe-surface inventory is now: alloc-core/base (2 fns) +
  alloc-st/raw (5 fns + trait-facing scoped allows). CI counts `unsafe`
  occurrences; growth requires an ADR amend.
- Miri runs alloc-st's entire engine (StaticBase backing, no OS calls)
  — freelist provenance, meta transitions, span recycle all checked.
- alloc-mt (S2) will replace `&mut self` discipline with span-owner
  queues; this ADR's inventory is the baseline it must not regress from.
