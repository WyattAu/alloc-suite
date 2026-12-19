//! S2.03 duel: `OwnerQueue` (intrusive drain-swap) vs `MessageQueue`
//! (bounded Vyukov ring) — first performance signal for the remote-free
//! design decision.
#![allow(clippy::expect_used, clippy::unwrap_used)] // example ergonomics
//!
//! NOT a PRE-REG-gated claim: this is an internal design benchmark on a
//! synthetic pattern (no real blocks). The S2.03 gate re-runs the duel
//! through the certified harness on real block flows.
//!
//! Pattern: T producers × `ops_per` enqueues of unique ids, then the
//! owner drains everything. Wall-clock min of `rounds` runs, pinned by
//! the caller. Reports ns/enqueue per design.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Instant;

use alloc_mt::remote::{Cell, MessageQueue, Node, OwnerQueue};

const PRODUCERS: usize = 2;
const OPS_PER: usize = 500_000;

fn now() -> Instant {
    Instant::now()
}

/// `OwnerQueue` duel round: T producers enqueue `OPS_PER` unique ids each;
/// wall-clock of the enqueue phase (owner drains after join, outside
/// timing).
#[allow(clippy::indexing_slicing)] // duel-local: ids bounded by construction
fn owner_queue_round() -> u128 {
    let cap = PRODUCERS * OPS_PER + 8;
    let nodes: &'static [Node] = Box::leak(
        (0..cap)
            .map(|_| Node::new())
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let q = Arc::new(OwnerQueue::new());
    let barrier = Arc::new(Barrier::new(PRODUCERS + 1));

    let mut handles = Vec::new();
    for t in 0..PRODUCERS {
        let q = Arc::clone(&q);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            let base = t * OPS_PER;
            for i in 0..OPS_PER {
                q.push(nodes, base + i);
            }
        }));
    }
    let t0 = now();
    barrier.wait();
    for h in handles {
        h.join().expect("producer joins");
    }
    let elapsed = t0.elapsed().as_nanos();
    // drain outside timing
    let mut it = q.drain_swap();
    let mut drained = 0usize;
    while it != alloc_mt::remote::NIL {
        it = nodes[it].next.load(Ordering::Relaxed);
        drained += 1;
    }
    assert_eq!(drained, PRODUCERS * OPS_PER, "no loss");
    elapsed
}

/// `MessageQueue` duel round (same pattern, ring cells).
fn message_queue_round() -> u128 {
    // exact pow2 >= total pushes: capacity() rounds the slice down to
    // the largest pow2, and the harness spins on try_push failures
    // (a full ring must never be reachable here)
    let cap_cells = 1usize << 21;
    let ring: &'static [Cell] = Box::leak(
        (0..cap_cells)
            .map(Cell::new)
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let q = Arc::new(MessageQueue::new(ring));
    let barrier = Arc::new(Barrier::new(PRODUCERS + 1));

    let mut handles = Vec::new();
    for t in 0..PRODUCERS {
        let q = Arc::clone(&q);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            let base = t * OPS_PER;
            for i in 0..OPS_PER {
                while !q.try_push(base + i) {
                    std::hint::spin_loop();
                }
            }
        }));
    }
    let t0 = now();
    barrier.wait();
    for h in handles {
        h.join().expect("producer joins");
    }
    let elapsed = t0.elapsed().as_nanos();
    let mut drained = 0usize;
    while q.try_pop().is_some() {
        drained += 1;
    }
    assert_eq!(drained, PRODUCERS * OPS_PER, "no loss");
    elapsed
}

fn main() {
    let rounds = 3;
    for (name, f) in [
        ("owner_queue", owner_queue_round as fn() -> u128),
        ("message_queue", message_queue_round as fn() -> u128),
    ] {
        let mut best = u128::MAX;
        for _ in 0..rounds {
            let t = f();
            if t < best {
                best = t;
            }
        }
        println!(
            "{name}: {best} ns for {} enqueues (min of {rounds})",
            PRODUCERS * OPS_PER
        );
    }
}
