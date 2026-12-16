# ADR-0012: allocator metadata must not be allocated by the allocator itself

Status: ACCEPTED (finding 2026-12-16) · Implementation: NEXT SESSION
(found while wiring the first global-allocator campaign, S1.06)

## Context

`GlobalStAlloc` (alloc-st, feature `global`) installs `StAlloc<MmapBase>`
as the process allocator. `StAlloc`'s own bookkeeping (`superpages`,
`spans`, `free_spans`, per-class `available`/`full`, `dedicated*`) uses
`alloc::vec::Vec` — which allocates through the global allocator, i.e.
through `GlobalStAlloc` itself.

gdb backtrace of the first campaign crash:

```
MmapBase::reserve            <- OOM-path
StAlloc::take_free_span
GlobalStAlloc::alloc
RawVec::grow_one             <- Vec push on metadata
StAlloc::take_free_span
GlobalStAlloc::alloc
RawVecInner::finish_grow     <- std's own Vec growth
```

A metadata `Vec` growth re-enters the allocator while `&mut self` is held
mid-mutation of the very structures being grown: undefined behavior and a
guaranteed segfault. glibc and mimalloc versions of the harness run fine;
only the self-hosted variant crashes.

## Decision

Metadata allocation must go **directly to the base** (`BaseAlloc`),
never through the global allocator:

1. Replace `Vec` in `StAlloc` with `MetaVec<T>`, a small growable array
   (`ptr/len/cap`) whose growth calls `base.reserve` (mmap) and copies.
   No `alloc` involvement.
2. `MetaVec` is `Copy`-element only (all stored types are: `Region`,
   `SpanInfo`, `u32`, `usize`, `MetaVec<usize>`).
3. Old metadata regions are leaked on growth in v0 (they are tiny and
   bounded by heap growth); returning them to the base is a follow-up.
4. The `global` wrapper's own `UnsafeCell` static stays allocation-free
   (already true).

## Consequences

- The recursion disappears structurally: no path from `GlobalStAlloc`
  back into itself.
- `MetaVec` is no_std, safe (no unsafe beyond the base seam it reuses),
  and gets its own unit tests (growth preserves elements, returns
  `Option` on OOM).
- Same fix applies to any future self-hosted allocator (alloc-c).
- Until this lands, the `global-st` harness variant is documented BROKEN
  in docs/CAMPAIGN-G0.md §S1.06 and no alloc-st numbers are claimed
  against mimalloc/glibc.
