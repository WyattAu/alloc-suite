# alloc-mt — requirements and verification ledger (S2.x)

Multithreaded front-end over alloc-st heaps: thread→heap binding, remote-free
routing, and the inter-thread queues that carry freed-block addresses.

## REQ-MT-001 — thread→heap binding
- Each thread binds to exactly one heap; the binding is stable for the
  thread's lifetime unless explicitly rebalanced (S2.01 registry).
- Foreign frees resolve the owning heap by super-page start (the
  allocator publishes `superpage_starts()`; the registry syncs it).

## REQ-MT-002 — remote-free routing
- A free on thread T of memory owned by heap H≠T lands on a per-owner
  remote-free queue (address chain), never on H's interior structures.
- The owner drains its queue into the local engine via
  `free_remote_chain` (single writer per heap: the owner).

## REQ-MT-003 — queues are linearizable per direction
- `MessageQueue` (bounded Vyukov MPMC ring): pushes linearize at the
  ticket CAS, pops at the dequeue CAS; FIFO in ticket order.
- `OwnerQueue` (intrusive drain-swap list): pushes lock-free, drain is
  a single swap by the owner.

## REQ-MT-004 — degenerate capacity is refused, not misbehaved
- A 1-cell ring reports `capacity() == 0` (the Vyukov writable ticket
  aliases the published sequence at cap 1) and refuses both directions.

## Verification log

| date | tier | scope | result |
|---|---|---|---|
| 2026-12-18 | loom | OwnerQueue 2-producer loss/dup model; concurrent drain subset model; MessageQueue FIFO cap-2 model | 3/3 green |
| 2026-12-18 | integration | cross-free: remote chains drained by owner, registry Send/Sync contracts | green |
| 2026-12-19 | unit | `remote_boundaries` (cap-4 full boundary, wrap lap, non-pow2 prefix, degenerate cap-1, interleaved drain) | **6/6 — caught the ADR-0014 livelock** (full diff `1 − m·cap` missed by `== -1` check; every ring with cap > 2 spun forever when full; found by a single-threaded probe before any MT measurement ran) |
| 2026-12-19 | loom | cap-4 boundary model: 2 producers × 3 attempts, exactly `cap` succeed under every interleaving | 4/4 green |
| 2026-12-19 | bench | queue duel, 1M contended enqueues, min-of-3, workstation at load ~10 | **first signal only (PRE-REG: not admissible for decisions)**: OwnerQueue ~14.1 ns/enqueue, MessageQueue ~23.3 ns/enqueue; drain-swap design wins the push-heavy path by ~1.65× under contention; re-measure canary-gated on a quiet window before the S2.03 design decision |
| 2026-12-19 | miri | queue paths under miri | pending — scheduled after the alloc-st engine certification completes on host01 (memory-serial: `--test-threads=1`; parallel miri threads OOM a 5 G-available host at SIGKILL, observed twice 2026-12-19) |

## Known limits (declared, not defects)
- Loom models are small by necessity (state-space explosion); after the
  ADR-0014 find, every boundary claim needs a deterministic test at
  cap ≥ 4 **in addition to** the loom model. A loom model mirrors its
  implementation — exhaustive proof of a mirrored-wrong protocol
  succeeds (estate incident filed 2026-12-19).
- Duel numbers are workstation-load-context; PRE-REG v7 admits them
  for design signal only.
