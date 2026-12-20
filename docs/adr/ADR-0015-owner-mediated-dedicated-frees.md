# ADR-0015: owner-mediated dedicated frees (no foreign-thread engine access)

Status: PROPOSED (finding 2026-12-20, coverage pass 3) · Implementation: S2.02
(registered in ROADMAP §12; T2 blast-radius — design first, patch second)

## Context

`Registry::dealloc`'s fast route reads the block's span meta to find the
owner. Dedicated regions (allocations larger than one span, served
directly from the base) have no span meta — the read lands in the
region itself, validation fails, and dealloc falls to the slow route:
scan bookkeeping for the owning heap, then call
`(*slot.engine.get()).dealloc(ptr, layout)` **directly from the
freeing thread**.

That direct call violates alloc-mt's single-owner contract: the engine
is an `UnsafeCell<StAlloc<B>>` touched only by its owner ordinal
(fast paths take `&mut self` semantics through the raw pointer). A
foreign thread executing `engine.dealloc` while the owner is mid-alloc
(`Registry::alloc` → `engine.alloc` on the same slot) is a data race —
two writers, no synchronization, on a `&mut`-contracted structure.

Found during coverage pass 3: the observation hook
(`dedicated_region_count`) exposed that the slow route never fired in
tests because dedicated regions were never registered in bookkeeping
(defect #7, fixed in `2eec5a7` — sync gate + post-alloc sync). With
registration fixed, the slow route now fires and the race is live.

Compounding hazard: the same alloc-time sync that now registers
dedicated regions is also the only thing that makes the slow route
find the owner at all — a dedicated block freed before any owner alloc
pre-`2eec5a7` leaked silently. Both halves of that defect class (silent
leak, unsynchronized route) share one root cause: dedicated frees have
no owner-mediated path the way small blocks do.

## Decision

Route dedicated frees through the owner, exactly like small blocks —
reusing the existing chain-swap discipline rather than inventing a new
queue:

1. **Second chain per heap slot.** `HeapSlot` gains
   `dedicated_chain: AtomicUsize` (same protocol as `chain`:
   `usize::MAX` = empty, head id swaps in via CAS).
2. **The block carries its own layout.** Before chaining, the freeing
   thread writes `(layout.size, layout.align)` into the block's first
   16 bytes — the memory is ours while allocated (the same ownership
   rule that already lets the small-block route write a chain pointer
   into the block). Blocks are ≥ 2×SPAN_BYTES, so 16 bytes is nothing.
3. **Slow route queues, never touches the engine.** The bookkeeping
   scan yields the owner ordinal; the freeing thread chain-queues the
   block address on `heaps[owner].dedicated_chain` and returns. No
   foreign engine access, no lock held across the engine call.
4. **The owner drains both chains.** `Registry::alloc`'s drain step
   currently swaps `chain` and calls `free_remote_chain`. It now also
   swaps `dedicated_chain` and walks it: for each address, read the
   stored `(size, align)` back, reconstruct the `Layout`, call
   `engine.dealloc` — from the owner thread, serialized with the
   owner's own allocs by construction.

## Why this shape

- **Zero new synchronization primitives.** The chain-swap protocol is
  already loom-modeled (`tests/remote_loom.rs`) and proven; the
  dedicated chain is the same primitive with 16-byte payloads.
- **The block is the message.** Layout-in-block avoids a parallel
  metadata structure and mirrors how the small-block chain already
  stores its next pointer in-block.
- **The owner's dealloc is `&mut`-safe by construction** — it runs on
  the owner's thread between the owner's own operations, exactly where
  every other engine mutation happens.
- **Bookkeeping keeps its job** (owner lookup), loses its hazard
  (foreign engine call).

## Consequences

- `Registry::dealloc`'s slow route shrinks to: scan bookkeeping →
  stamp layout → chain-queue → return. The direct engine call
  disappears (the ADR-0011-family hazard is removed, not allowed).
- Free latency for foreign dedicated frees becomes asynchronous (the
  region frees on the owner's next alloc, not inline). Dedicated frees
  are rare (large objects); the bounded deferral matches the small-
  block design's existing trade.
- `drain()` grows a second swap; alloc gains one branch — fast path
  unchanged for local frees and small blocks.
- Tests: `registry_paths::dedicated_region_frees_through_the_slow_route`
  gains a bookkeeping-shape assertion (entry removed, region actually
  freed — engine `dedicated_region_count()` drops); a new test drives
  two dedicated regions freed from two foreign threads while the owner
  allocs continuously (the race window, now serialized by construction).
- S2.02's "remote free v1" deliverable absorbs this — it is the same
  owner-mediated pattern generalized.

## Alternatives rejected

- **Per-engine mutex on the slow route.** A lock serializes the race
  but adds a lock to the owner's alloc path (or a second lock domain
  to reason about) — against the zero-atomics-on-fast-path doctrine.
- **Route by scanning every engine's `dedicated_regions()` from the
  foreign thread.** Same race, plus an O(heaps × regions) scan under
  concurrency.
- **Global free-list for dedicated regions (no owner concept).**
  Loses the per-thread locality the whole S2 architecture exists for;
  dedicated regions are the *large* allocations — cross-thread freeing
  of large blocks is exactly where mimalloc-style designs keep owner
  affinity.
EOF
git add docs/adr/ADR-0015-owner-mediated-dedicated-frees.md && git commit -qm "ADR-0015 (PROPOSED): owner-mediated dedicated frees — chain-swap the layout in-block, never touch a foreign engine (race finding from coverage pass 3)" && git push -q && git log --oneline -1