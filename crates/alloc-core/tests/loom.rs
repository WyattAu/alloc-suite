//! Loom scaffold (S1.04): the concurrency model harness pattern, exercised
//! now on the only shared-state primitive alloc-core has — `StaticBase`'s
//! atomic single-claim — so the harness shape is proven before alloc-mt's
//! remote-free queues arrive (S2.02) and inherit it.
//!
//! Loom rules honored here: `loom::thread`/`loom::sync::Arc` (std thread
//! cannot be interleaved), backing constructed *inside* the model closure
//! (a `static` would leak claimed-state across interleavings — leaked
//! per-iteration slices keep iterations independent).
//!
//! Run natively: `cargo test --test loom --features base-static`
//! (exhaustive interleavings — seconds here, minutes for alloc-mt later);
//! CI runs it nightly, not per-push.

#![cfg(all(not(target_family = "wasm"), feature = "base-static"))]
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test ergonomics

use core::num::NonZeroUsize;
use core::sync::atomic::AtomicU8;

use alloc_core::base::{BaseAlloc, BaseError, StaticBase};

fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).expect("test constants are nonzero")
}

#[test]
fn staticbase_bump_is_capacity_exact_under_two_threads() {
    loom::model(|| {
        // 64-byte chunk, two 40-byte requests: exactly one can win.
        let chunk: Vec<AtomicU8> = (0..64).map(|_| AtomicU8::new(0)).collect();
        let backing: &'static [AtomicU8] = Box::leak(chunk.into_boxed_slice());
        let base = loom::sync::Arc::new(StaticBase::wrap(backing).expect("wraps"));

        let b2 = base.clone();
        let h1 = loom::thread::spawn(move || base.reserve(nz(40), 0));
        let h2 = loom::thread::spawn(move || b2.reserve(nz(40), 0));

        let a = h1.join().expect("t1 joins");
        let b = h2.join().expect("t2 joins");
        let wins = usize::from(a.is_ok()) + usize::from(b.is_ok());
        assert_eq!(wins, 1, "exactly one 40-byte claim fits a 64-byte chunk");
        if a.is_err() {
            assert!(matches!(a, Err(BaseError::OutOfMemory)), "loser sees OOM");
        } else {
            assert!(matches!(b, Err(BaseError::OutOfMemory)), "loser sees OOM");
        }
    });
}

#[test]
fn staticbase_bump_regions_are_disjoint_when_both_fit() {
    loom::model(|| {
        let chunk: Vec<AtomicU8> = (0..64).map(|_| AtomicU8::new(0)).collect();
        let backing: &'static [AtomicU8] = Box::leak(chunk.into_boxed_slice());
        let base = loom::sync::Arc::new(StaticBase::wrap(backing).expect("wraps"));

        let b2 = base.clone();
        let h1 = loom::thread::spawn(move || base.reserve(nz(32), 0));
        let h2 = loom::thread::spawn(move || b2.reserve(nz(16), 0));

        let a = h1.join().expect("t1 joins").expect("32 B fits");
        let b = h2.join().expect("t2 joins").expect("16 B fits");
        assert!(a.end() <= b.start() || b.end() <= a.start(), "disjoint");
    });
}
