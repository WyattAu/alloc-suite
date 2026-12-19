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

use alloc_mt::remote::{Cell, MessageQueue};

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
