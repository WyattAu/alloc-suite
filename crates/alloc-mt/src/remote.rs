//! Remote-free queues: the cross-thread free handoff.
//!
//! Two designs, dueled by benchmark later (S2.03) but proven now:
//!
//! 1. [`OwnerQueue`] — intrusive Treiber-style list with **drain-swap**:
//!    producers CAS-push onto a shared head; the owner atomically swaps
//!    the whole list to NIL and walks it privately. The swap makes the
//!    owner's walk race-free and ABA-free *by construction* (it never
//!    re-reads a node another thread can mutate); producers only ever
//!    push, and a failed CAS simply retries with the fresh head. The
//!    classic ABA bug lives in *pop*, which is never done concurrently.
//!
//! 2. [`MessageQueue`] — bounded MPMC ring (Vyukov sequence-numbered
//!    cells, the design snmalloc's remote frees resemble): producers
//!    claim a ticket with CAS, write the cell, publish by bumping the
//!    cell's sequence; the owner consumes in ticket order equally. Bounded
//!    by construction, so a full queue returns `false` and the caller
//!    falls back (free locally) rather than allocating.
//!
//! Both are index-based (`usize` ids into caller-owned storage): no
//! pointers transit the queues, which keeps them loom-modelable and
//! matches alloc-st's provenance discipline (slot indices, never pointer
//! round-trips).

use crate::sync::{AtomicUsize, Ordering};

/// Empty-list / no-item marker (id space).
pub const NIL: usize = usize::MAX;

/// Intrusive node: the queue only touches `next`.
#[repr(C)]
pub struct Node {
    /// Next node id (NIL = end). Written by the pusher before its CAS
    /// publishes the node; read only by the owner after drain-swap.
    pub next: AtomicUsize,
}

impl Node {
    /// A detached node.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next: AtomicUsize::new(NIL),
        }
    }
}

impl Default for Node {
    fn default() -> Self {
        Self::new()
    }
}

/// Unbounded intrusive owner-queue (drain-swap design).
///
/// Contract: each node id is pushed at most once while off-list (the
/// block's ownership rule enforces this upstream: a block is freed
/// once). The owner is the only drainer.
pub struct OwnerQueue {
    head: AtomicUsize,
}

impl OwnerQueue {
    /// Empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self {
            head: AtomicUsize::new(NIL),
        }
    }

    /// Push node `id` (its `next` is overwritten). Producer-safe.
    pub fn push(&self, nodes: &[Node], id: usize) {
        let Some(node) = nodes.get(id) else {
            return; // invalid id: no-op (total-function discipline)
        };
        let mut head = self.head.load(Ordering::Acquire);
        loop {
            node.next.store(head, Ordering::Relaxed);
            match self
                .head
                .compare_exchange_weak(head, id, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return,
                Err(now) => head = now, // retry with the fresh head
            }
        }
    }

    /// Claim the whole list: returns the head id (NIL if empty). Only
    /// the owner may call this. The chain is private to the caller until
    /// nodes are re-pushed.
    pub fn drain_swap(&self) -> usize {
        self.head.swap(NIL, Ordering::AcqRel)
    }

    /// True if the list looks empty (owner-only diagnostic; a racing
    /// push may flip it immediately).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.head.load(Ordering::Acquire) == NIL
    }
}

impl Default for OwnerQueue {
    fn default() -> Self {
        Self::new()
    }
}

/// One ring cell: payload + publication sequence.
pub struct Cell {
    /// Sequence: `pos` = writable for ticket `pos`; `pos + 1` = readable.
    pub seq: AtomicUsize,
    /// Payload (block id).
    pub data: AtomicUsize,
}

impl Cell {
    /// Cell `i` of a fresh ring of capacity `cap` starts ready for
    /// ticket `i`.
    #[must_use]
    pub fn new(i: usize) -> Self {
        Self {
            seq: AtomicUsize::new(i),
            data: AtomicUsize::new(NIL),
        }
    }
}

/// Bounded MPMC ring over caller-owned cells (capacity = `cells.len()`,
/// must be a power of two and ≥ 1).
pub struct MessageQueue<'a> {
    cells: &'a [Cell],
    enqueue: AtomicUsize,
    dequeue: AtomicUsize,
}

impl<'a> MessageQueue<'a> {
    /// Ring over `cells` (power-of-two length; a non-pow2 slice serves
    /// the largest pow2 prefix, keeping the mask exact).
    #[must_use]
    pub fn new(cells: &'a [Cell]) -> Self {
        Self {
            cells,
            enqueue: AtomicUsize::new(0),
            dequeue: AtomicUsize::new(0),
        }
    }

    /// Usable capacity (largest pow2 ≤ `cells.len()`; minimum 2). A
    /// 1-cell ring is degenerate — at cap 1 the writable ticket aliases
    /// the published sequence — and reports capacity 0.
    #[must_use]
    pub fn capacity(&self) -> usize {
        let n = self.cells.len();
        if n < 2 {
            0
        } else {
            1usize << (usize::BITS - 1 - n.leading_zeros())
        }
    }

    /// Try to enqueue `id`; `false` when full (caller frees locally).
    pub fn try_push(&self, id: usize) -> bool {
        let cap = self.capacity();
        if cap == 0 {
            return false;
        }
        let mask = cap - 1;
        let mut pos = self.enqueue.load(Ordering::Relaxed);
        loop {
            let Some(cell) = self.cells.get(pos & mask) else {
                return false;
            };
            let seq = cell.seq.load(Ordering::Acquire);
            // Signed Vyukov difference: negative ⇒ the slot still belongs
            // to an older lap → full. The full diff is `1 - m*cap` for
            // lap m ≥ 1, so a bare `== -1` check only works at cap 2 and
            // livelocks every larger ring (found 2026-12-19, mq_probe).
            #[allow(clippy::cast_possible_wrap)] // intentional: signed Vyukov diff
            let lag = seq.wrapping_sub(pos) as isize;
            if lag < 0 {
                return false;
            }
            if lag != 0 {
                // stale ticket snapshot: another producer claimed it
                pos = self.enqueue.load(Ordering::Relaxed);
                continue;
            }
            match self.enqueue.compare_exchange_weak(
                pos,
                pos.wrapping_add(1),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    cell.data.store(id, Ordering::Relaxed);
                    cell.seq.store(pos.wrapping_add(1), Ordering::Release);
                    return true;
                }
                Err(now) => pos = now,
            }
        }
    }

    /// Try to dequeue in ticket order; `None` when empty. Owner-safe,
    /// also multi-consumer-safe by the same protocol.
    pub fn try_pop(&self) -> Option<usize> {
        let cap = self.capacity();
        if cap == 0 {
            return None;
        }
        let mask = cap - 1;
        let mut pos = self.dequeue.load(Ordering::Relaxed);
        loop {
            let cell = self.cells.get(pos & mask)?;
            let seq = cell.seq.load(Ordering::Acquire);
            // Signed Vyukov difference (see try_push): negative ⇒ not
            // published for this ticket yet → empty. Robust for every
            // lap/capacity, not just the `== -1` lap-boundary case.
            #[allow(clippy::cast_possible_wrap)] // intentional: signed Vyukov diff
            let lag = seq.wrapping_sub(pos.wrapping_add(1)) as isize;
            if lag < 0 {
                // not yet published → empty
                return None;
            }
            if lag != 0 {
                pos = self.dequeue.load(Ordering::Relaxed);
                continue;
            }
            match self.dequeue.compare_exchange_weak(
                pos,
                pos.wrapping_add(1),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    let id = cell.data.load(Ordering::Relaxed);
                    cell.seq.store(pos.wrapping_add(cap), Ordering::Release);
                    return Some(id);
                }
                Err(now) => pos = now,
            }
        }
    }
}
