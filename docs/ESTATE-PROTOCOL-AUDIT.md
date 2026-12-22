# ESTATE PROTOCOL AUDIT (2026-12-23)

Read-only sweep for hand-rolled lock-free protocols that duplicate estate kits,
after alloc-mt's MessageQueue reimplementation reintroduced a fixed Vyukov bug
(ADR-0014). Repos checked: alloc-suite, vane, uring-kit, os-core, metrics-kit,
book-kit, executor-kit, slab-pool, pgrust, shm-rings, cas-kit, shared-state,
eventbus, breaker, peregrine, actor-kit.

## Divergence risks (upstream drafts prepared, NOT sent)

| Repo / location | Protocol | Finding | Severity |
|---|---|---|---|
| vane `crates/vane-observe/src/ring.rs:82,119` | Vyukov MPMC | accepts CAP=1 (ds-mpmc refuses); lap diff `seq as isize - pos as isize` instead of `wrapping_sub` (debug overflow near isize::MAX) | medium |
| uring-kit `src/relay.rs:72,90` | seq-guarded SPSC | accepts CAP=1 (ds-ring refuses — publish/recycle sequences collide) | low |
| os-core `crates/omni-ring/src/spsc.rs:92,102` | Lamport SPSC | non-wrapping `pos - tail` underflows at counter wrap (debug panic) | low |
| metrics-kit `src/exemplar.rs:99-122` | seqlock | reader reads data Relaxed, validates with Acquire seq load, no acquire fence between; book-kit documents relaxed seqlock copies as unsound | **high** (soundness) |
| pgrust `crates/_support/mcx/src/ladder_stats.rs:551-574` | seqlock-style | second seq check Relaxed (telemetry only) | minor |

## Verified correct (no action)
- book-kit `src/book.rs:539-557` seqlock (SeqCst; the estate reference)
- executor-kit `exec-core/src/task.rs` Treiber (single-consumer pop → no ABA)
- slab-pool Treiber (tagged pointer defeats ABA)
- alloc-mt OwnerQueue drain-swap + heap Treiber chains (ABA-safe by whole-list swap)
- vane `vane-kernel/src/spsc.rs` is a ds-ring re-export (correct consolidation)
- No hand-rolled Michael-Scott queues in public repos

## Draft R0 issue texts

### metrics-kit (highest)
Title: seqlock reader in exemplar.rs lacks an acquire fence between data reads and the sequence validation
Body: `src/exemplar.rs:99-122` reads the data fields with Relaxed loads, then validates with an Acquire load of the sequence. Without an acquire fence after the data reads, the CPU may reorder data loads past the sequence validation, accepting a torn value. book-kit's seqlock (`src/book.rs:539`) uses SeqCst for exactly this reason and is the documented estate reference. Repro/gate: loom model of a reader/writer pair with the current ordering should find the torn-read interleaving; the fix is `fence(Acquire)` between data reads and the second seq load (or SeqCst as book-kit does).

### vane
Title: vane-observe ring accepts CAP=1 and computes the Vyukov lap diff without wrapping arithmetic
Body: ds-mpmc refuses CAP=1 at compile time because at cap 1 the writable ticket aliases the published sequence (alloc-mt found the same collision empirically, 2026-12-20). Also `seq as isize - pos as isize` overflows in debug builds near isize::MAX; the canonical form is `seq.wrapping_sub(pos) as isize`. Suggest adopting ds-mpmc directly (vane-kernel already re-exports ds-ring for SPSC).

### uring-kit
Title: relay SPSC ring accepts CAP=1, which ds-ring refuses
Body: at cap 1 the publish and recycle sequences collide (ds-ring's compile-time refusal documents this). Suggest matching ds-ring's minimum or adopting it.

### os-core
Title: omni-ring SPSC head/tail distance can underflow at counter wrap
Body: `pos - tail` is non-wrapping; after usize::MAX wrap the subtraction panics in debug and yields a huge value in release. Use `wrapping_sub` with the usual mask discipline, or adopt ds-ring.

## Method note
Divergence risk is judged against the kit implementation, not written from
scratch: the audit's value is exactly the "we reimplemented a fixed bug"
class. Sending the drafts is the operator's call (Tier-1 gate).
