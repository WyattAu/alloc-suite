//! `OwnerQueue` basic-path coverage: chain order, drain semantics,
//! invalid-id total-function behavior, and `is_empty` diagnostics. The
//! concurrent interleavings stay with the loom models; these pin the
//! sequential contract that the models assume.

// Test ergonomics.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use alloc_mt::remote::{Node, OwnerQueue, NIL};

#[test]
fn empty_queue_drains_nil_and_reports_empty() {
    let q = OwnerQueue::new();
    assert!(q.is_empty());
    assert_eq!(q.drain_swap(), NIL, "drain of empty is NIL");
    assert!(q.is_empty(), "still empty after drain");
}

#[test]
fn pushes_build_a_lifo_chain_and_drain_claims_it_whole() {
    let nodes: Vec<Node> = (0..4).map(|_| Node::new()).collect();
    let q = OwnerQueue::new();
    for id in 0..4 {
        q.push(&nodes, id);
    }
    assert!(!q.is_empty(), "pushes make it non-empty");
    let head = q.drain_swap();
    assert!(q.is_empty(), "drain swaps NIL in");
    // LIFO: last pushed sits at the head
    assert_eq!(head, 3);
    // walk the whole chain: 3 -> 2 -> 1 -> 0 -> NIL, each exactly once
    #[allow(clippy::indexing_slicing)] // ids < 4 by construction; bounded walk below
    let walk = |head: usize| {
        let mut seen = [false; 4];
        let mut it = head;
        let mut steps = 0;
        while it != NIL {
            assert!(it < 4, "id in range");
            // proven bound: it < 4
            #[allow(clippy::indexing_slicing)]
            {
                assert!(!seen[it], "no duplicates");
                seen[it] = true;
                it = nodes[it].next.load(core::sync::atomic::Ordering::Relaxed);
            }
            steps += 1;
            assert!(steps <= 4, "chain terminates");
        }
        (seen, steps)
    };
    let (seen, steps) = walk(head);
    assert_eq!(steps, 4);
    assert!(seen.iter().all(|&s| s), "every pushed id recovered");
}

#[test]
fn repush_after_drain_reuses_nodes() {
    let nodes: Vec<Node> = (0..2).map(|_| Node::new()).collect();
    let q = OwnerQueue::new();
    q.push(&nodes, 0);
    assert_eq!(q.drain_swap(), 0);
    // re-push the same node (the ownership rule: once drained, the
    // block id may re-enter when the block is freed again)
    q.push(&nodes, 1);
    q.push(&nodes, 0);
    assert_eq!(q.drain_swap(), 0, "LIFO head is the last push");
    assert!(q.is_empty());
}

#[test]
fn invalid_ids_are_no_ops() {
    let nodes: Vec<Node> = (0..2).map(|_| Node::new()).collect();
    let q = OwnerQueue::new();
    q.push(&nodes, 99); // out of range: no-op
    q.push(&[], 0); // empty slice: no-op
    assert!(q.is_empty(), "invalid ids never enter the chain");
    assert_eq!(q.drain_swap(), NIL);
}

#[test]
fn drain_then_is_empty_then_push_again() {
    let nodes: Vec<Node> = (0..3).map(|_| Node::new()).collect();
    let q = OwnerQueue::new();
    assert!(q.is_empty());
    q.push(&nodes, 2);
    assert!(!q.is_empty());
    let head = q.drain_swap();
    assert_eq!(head, 2);
    assert!(q.is_empty(), "drain empties");
    q.push(&nodes, 1);
    assert!(!q.is_empty(), "post-drain push re-arms");
    assert_eq!(q.drain_swap(), 1);
}

#[test]
fn default_constructors_are_empty_queues() {
    let q = OwnerQueue::default();
    assert!(q.is_empty());
    assert_eq!(q.drain_swap(), NIL);
    let n = alloc_mt::remote::Node::default();
    assert_eq!(n.next.load(core::sync::atomic::Ordering::Relaxed), NIL);
}
