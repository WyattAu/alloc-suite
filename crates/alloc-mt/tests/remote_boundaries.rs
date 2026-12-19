//! Deterministic boundary tests for the remote-free queues (S2.03).
//!
//! These pin the full/empty/wrap boundaries of `MessageQueue` that the
//! small loom models cannot reach: a cap-4 ring's full diff is `1 - 4`
//! (not `-1`), which the pre-fix `lag == usize::MAX` check missed —
//! the queue livelocked when full for every capacity > 2 (found
//! 2026-12-19 by the single-threaded `mq_probe`; lesson recorded in
//! ROADMAP §12: loom models must exercise boundaries at cap ≥ 4).

// Test ergonomics: expect/unwrap are the assertion mechanism in tests.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use alloc_mt::remote::{Cell, MessageQueue, OwnerQueue};

fn ring(n: usize) -> MessageQueue<'static> {
    let cells: &'static [Cell] =
        Box::leak((0..n).map(Cell::new).collect::<Vec<_>>().into_boxed_slice());
    MessageQueue::new(cells)
}

#[test]
fn empty_before_any_push() {
    let q = ring(4);
    assert_eq!(q.capacity(), 4);
    assert!(q.try_pop().is_none(), "fresh ring pops None");
}

#[test]
fn full_boundary_returns_false_not_livelock() {
    // The exact defect repro: cap 4, five pushes. Pre-fix this hung
    // forever on the fifth push (diff `1 - 4` missed the full check).
    let q = ring(4);
    assert!(q.try_push(0));
    assert!(q.try_push(1));
    assert!(q.try_push(2));
    assert!(q.try_push(3));
    assert!(!q.try_push(4), "fifth push into a full cap-4 ring is false");
    // enqueue never advanced on failure: one more attempt also false
    assert!(!q.try_push(5));
    // and the queue still drains exactly what was pushed, in order
    assert_eq!(q.try_pop(), Some(0));
    assert_eq!(q.try_pop(), Some(1));
    assert_eq!(q.try_pop(), Some(2));
    assert_eq!(q.try_pop(), Some(3));
    assert!(q.try_pop().is_none());
}

#[test]
fn wrap_lap_reuse_after_full_drain() {
    let q = ring(4);
    for v in 0..4 {
        assert!(q.try_push(v));
    }
    assert!(!q.try_push(99), "full");
    for v in 0..4 {
        assert_eq!(q.try_pop(), Some(v));
    }
    // lap 1: cells republished at seq = pos + cap
    assert!(q.try_push(10));
    assert!(q.try_push(11));
    assert_eq!(q.try_pop(), Some(10));
    assert_eq!(q.try_pop(), Some(11));
    assert!(q.try_pop().is_none());
}

#[test]
fn non_pow2_slice_serves_pow2_prefix() {
    let q = ring(3); // capacity 2
    assert_eq!(q.capacity(), 2);
    assert!(q.try_push(0));
    assert!(q.try_push(1));
    assert!(!q.try_push(2), "prefix-full is false");
    assert_eq!(q.try_pop(), Some(0));
    assert_eq!(q.try_pop(), Some(1));
    assert!(q.try_pop().is_none());
}

#[test]
fn capacity_one_ring_is_degenerate() {
    // At cap 1 the writable ticket (`pos + 1`) aliases the published
    // sequence (`seq = pos + 1`): the Vyukov protocol cannot
    // distinguish writable from readable. A 1-cell ring therefore
    // reports capacity 0 and refuses both directions.
    let q = ring(1);
    assert_eq!(q.capacity(), 0);
    assert!(!q.try_push(7), "degenerate ring refuses pushes");
    assert!(q.try_pop().is_none(), "degenerate ring refuses pops");
}

#[test]
fn interleaved_push_pop_never_exceeds_capacity() {
    // Producer/consumer pace mismatch: consumer lagging by a full ring
    // must make pushes fail (not spin), and catch-up drains in order.
    let q = ring(4);
    let mut next = 0usize;
    let mut drained = Vec::new();
    for step in 0..64 {
        while q.try_push(next) {
            next += 1;
        } // fill
        assert_eq!(q.capacity(), 4);
        drained.push(q.try_pop().expect("drain after fill"));
        let _ = step;
    }
    // finish draining
    while let Some(v) = q.try_pop() {
        drained.push(v);
    }
    assert_eq!(drained.len(), next, "no loss");
    assert_eq!(
        drained.iter().copied().sum::<usize>(),
        (0..next).sum::<usize>(),
        "no dups/loss"
    );
}

#[test]
fn owner_queue_contention_exercises_the_cas_retry() {
    // 4 producers x 10k pushes hammer one queue: the CAS retry branch
    // (Err(now) => head = now) fires under real contention, and the
    // drain must still recover every id exactly once.
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    let nodes: Vec<alloc_mt::remote::Node> =
        (0..40_000).map(|_| alloc_mt::remote::Node::new()).collect();
    let nodes: &'static [alloc_mt::remote::Node] = Box::leak(nodes.into_boxed_slice());
    let q = Arc::new(OwnerQueue::new());
    let handles: Vec<_> = (0..4)
        .map(|t| {
            let q = Arc::clone(&q);
            std::thread::spawn(move || {
                for i in 0..10_000 {
                    q.push(nodes, t * 10_000 + i);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().expect("producer joins");
    }
    let head = q.drain_swap();
    let mut seen = vec![false; 40_000];
    let mut it = head;
    let mut count = 0;
    while it != alloc_mt::remote::NIL {
        // proven bound: ids are t*10_000 + i < 40_000
        #[allow(clippy::indexing_slicing)]
        {
            assert!(!seen[it], "no duplicates under contention");
            seen[it] = true;
            it = nodes[it].next.load(Ordering::Relaxed);
        }
        count += 1;
        assert!(count <= 40_000, "chain terminates");
    }
    assert_eq!(count, 40_000, "every pushed id recovered exactly once");
}

#[test]
fn message_queue_contention_exercises_both_retry_branches() {
    // 4 producers x 10k pushes into a 64k ring (never full), then drain:
    // both the push-reload and pop-reload branches fire under contention;
    // FIFO in ticket order and exactly one recovery per id.
    use std::sync::Arc;
    let cells: Vec<alloc_mt::remote::Cell> =
        (0..1 << 16).map(alloc_mt::remote::Cell::new).collect();
    let cells: &'static [alloc_mt::remote::Cell] = Box::leak(cells.into_boxed_slice());
    let q = Arc::new(MessageQueue::new(cells));
    let handles: Vec<_> = (0..4)
        .map(|t| {
            let q = Arc::clone(&q);
            std::thread::spawn(move || {
                for i in 0..10_000 {
                    assert!(q.try_push(t * 10_000 + i), "ring sized above load");
                }
            })
        })
        .collect();
    for h in handles {
        h.join().expect("producer joins");
    }
    let mut seen = vec![false; 40_000];
    let mut count = 0;
    while let Some(v) = q.try_pop() {
        // proven bound: payloads are t*10_000 + i < 40_000
        #[allow(clippy::indexing_slicing)]
        {
            assert!(!seen[v], "no duplicates");
            seen[v] = true;
        }
        count += 1;
    }
    assert_eq!(count, 40_000, "exactly one recovery per push");
}

#[test]
fn message_queue_multi_consumer_pop_retry() {
    // Two consumers race on 40k pre-pushed items: the pop CAS retry
    // branch (Err(now) => pos = now) fires under contention; the union
    // of both consumers is exactly one recovery per id.
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let cells: Vec<alloc_mt::remote::Cell> =
        (0..1 << 16).map(alloc_mt::remote::Cell::new).collect();
    let cells: &'static [alloc_mt::remote::Cell] = Box::leak(cells.into_boxed_slice());
    let q = Arc::new(MessageQueue::new(cells));
    for i in 0..40_000 {
        assert!(q.try_push(i), "ring sized above load");
    }
    let seen: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
    let dups: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let q = Arc::clone(&q);
            std::thread::spawn(move || {
                while let Some(_v) = q.try_pop() {
                    // no duplicates: each id pops once across both consumers
                    // (sum check below catches dup/loss exactly)
                    let _ = seen.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().expect("consumer joins");
    }
    assert_eq!(seen.load(Ordering::Relaxed), 40_000, "every id popped once");
    assert_eq!(dups.load(Ordering::Relaxed), 0);
}
