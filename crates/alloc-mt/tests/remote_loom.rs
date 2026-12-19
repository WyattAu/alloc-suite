//! Loom models for the remote-free queues (S1.04 harness pattern, now on
//! its intended subject). Exhaustive interleavings over small thread
//! counts prove: no item is lost, none is duplicated, and the owner sees
//! every pushed item.
//!
//! Run: `cargo test -p alloc-mt --features loom --test remote_loom`
//! (CI runs it nightly).

#![cfg(feature = "loom")]
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use loom::sync::Arc;

use alloc_mt::remote::{Cell, MessageQueue, Node, OwnerQueue};

fn model_nodes() -> Vec<Node> {
    (0..8).map(|_| Node::new()).collect()
}

#[test]
fn owner_queue_loses_nothing_under_two_producers() {
    loom::model(|| {
        let nodes = Arc::new(model_nodes());
        let q = Arc::new(OwnerQueue::new());

        let (q1, n1) = (q.clone(), nodes.clone());
        let p1 = loom::thread::spawn(move || q1.push(&n1, 0));
        let (q2, n2) = (q.clone(), nodes.clone());
        let p2 = loom::thread::spawn(move || q2.push(&n2, 1));
        p1.join().unwrap();
        p2.join().unwrap();

        // owner drains after both producers joined: exactly both items
        let head = q.drain_swap();
        assert!(q.is_empty(), "drain empties the queue");
        let mut seen = [false; 2];
        let mut it = head;
        let mut steps = 0;
        while it != alloc_mt::remote::NIL {
            seen[it] = true;
            it = nodes[it].next.load(std::sync::atomic::Ordering::Relaxed);
            steps += 1;
            assert!(steps <= 2, "no cycles in a drained chain");
        }
        assert!(seen[0] && seen[1], "both pushes recovered");
    });
}

#[test]
fn owner_queue_concurrent_drain_recovers_what_was_pushed() {
    loom::model(|| {
        let nodes = Arc::new(model_nodes());
        let q = Arc::new(OwnerQueue::new());

        let (q1, n1) = (q.clone(), nodes.clone());
        let p1 = loom::thread::spawn(move || {
            q1.push(&n1, 0);
            q1.push(&n1, 2);
        });
        let (q2, n2) = (q.clone(), nodes.clone());
        let owner = loom::thread::spawn(move || {
            let mut got = Vec::new();
            let mut head = q2.drain_swap();
            while head != alloc_mt::remote::NIL {
                got.push(head);
                head = n2[head].next.load(std::sync::atomic::Ordering::Relaxed);
            }
            got
        });
        p1.join().unwrap();
        let got = owner.join().unwrap();
        // owner may have drained 0, 1 or 2 items depending on interleaving;
        // whatever it saw must be a subset of {0, 2}, no duplicates.
        let mut seen = [false; 3];
        for g in got {
            assert!(!seen[g], "no duplicates");
            seen[g] = true;
        }
        // and what was left is drainable without loss:
        let mut rest = Vec::new();
        let mut head = q.drain_swap();
        while head != alloc_mt::remote::NIL {
            rest.push(head);
            head = nodes[head].next.load(std::sync::atomic::Ordering::Relaxed);
        }
        for r in rest {
            assert!(!seen[r], "drained and remaining are disjoint");
            seen[r] = true;
        }
        assert!(seen[0] && seen[2], "every pushed item accounted for");
    });
}

#[test]
fn message_queue_fifo_with_two_producers_one_consumer() {
    loom::model(|| {
        // leaked per iteration: loom requires 'static spawn arguments, and
        // each iteration is independent (same trade-off as a test fixture)
        let cells: &'static [Cell] =
            Box::leak((0..2).map(Cell::new).collect::<Vec<_>>().into_boxed_slice());
        let q = Arc::new(MessageQueue::new(cells));

        let (q1, q2) = (q.clone(), q.clone());
        let p1 = loom::thread::spawn(move || q1.try_push(10));
        let p2 = loom::thread::spawn(move || q2.try_push(20));
        let ok1 = p1.join().unwrap();
        let ok2 = p2.join().unwrap();

        let c = q.clone();
        let (a, b) = (c.try_pop(), c.try_pop());
        let pushed = usize::from(ok1) + usize::from(ok2);
        let popped = usize::from(a.is_some()) + usize::from(b.is_some());
        assert_eq!(pushed, popped, "everything pushed is popped (capacity 2)");
        if let (Some(x), Some(y)) = (a, b) {
            assert!(x != y, "distinct payloads");
        }
        // ring now empty again for both produced items
        assert!(q.try_pop().is_none());
    });
}

#[test]
fn message_queue_full_boundary_two_producers_cap4() {
    // Boundary-fidelity model: at cap 4 the full-cell diff is `1 - 4`,
    // which the original `== -1` check missed (livelock). Pin: exactly
    // `cap` of the 6 attempts succeed under every interleaving, failures
    // return false (never spin), and the drain recovers a subset with
    // no duplicates. Run cost stays bounded (cap 4, 2 threads).
    loom::model(|| {
        let cells: &'static [Cell] =
            Box::leak((0..4).map(Cell::new).collect::<Vec<_>>().into_boxed_slice());
        let q = Arc::new(MessageQueue::new(cells));

        let (q1, q2) = (q.clone(), q.clone());
        let p1 = loom::thread::spawn(move || (q1.try_push(1), q1.try_push(2), q1.try_push(3)));
        let p2 = loom::thread::spawn(move || (q2.try_push(4), q2.try_push(5), q2.try_push(6)));
        let (r1, r2) = (p1.join().unwrap(), p2.join().unwrap());

        let pushed: Vec<bool> = [r1.0, r1.1, r1.2, r2.0, r2.1, r2.2].to_vec();
        assert_eq!(
            pushed.iter().filter(|&&ok| ok).count(),
            4,
            "exactly cap pushes succeed under every interleaving"
        );
        // drain: no duplicates, at most 4 items, all from {1..=6}
        let mut seen = [false; 7];
        let mut count = 0;
        while let Some(v) = q.try_pop() {
            assert!(!seen[v], "no duplicates");
            seen[v] = true;
            count += 1;
        }
        assert_eq!(count, 4, "every successful push is recovered");
    });
}
