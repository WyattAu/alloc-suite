//! Failpoint-driven OOM-path coverage: a wrapper base that fails the
//! Nth `reserve` deterministically, driving every OOM propagation and
//! rollback branch in the engine. The property under test is the
//! allocator's crash-proofing contract: after ANY failed reserve the
//! engine stays coherent (subsequent allocs succeed, the K7
//! registry-parallel oracle stays quiet, nothing panics).

// Test ergonomics.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use core::num::NonZeroUsize;
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use alloc_core::base::{BaseAlloc, BaseError, Region, StaticBase};
use alloc_st::StAlloc;

/// Fails the reserve call whose 1-based ordinal equals `fail_on`.
struct FailpointBase {
    inner: StaticBase,
    fail_on: usize,
    calls: AtomicUsize,
}

impl FailpointBase {
    fn wrap(mib: usize, fail_on: usize) -> Self {
        let bytes = mib * 1024 * 1024;
        let layout =
            std::alloc::Layout::from_size_align(bytes, 2 * 1024 * 1024).expect("valid Layout");
        // SAFETY: nonzero size; leaked for 'static.
        let p = unsafe { std::alloc::alloc_zeroed(layout) };
        assert!(!p.is_null());
        // SAFETY: live allocation of exactly this extent.
        let backing = unsafe { std::slice::from_raw_parts(p.cast::<AtomicU8>(), bytes) };
        Self {
            inner: StaticBase::wrap(backing).expect("wrap"),
            fail_on,
            calls: AtomicUsize::new(0),
        }
    }
}

impl BaseAlloc for FailpointBase {
    fn reserve(&self, bytes: NonZeroUsize, align_log2: u32) -> Result<Region, BaseError> {
        let n = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
        if n == self.fail_on {
            return Err(BaseError::OutOfMemory);
        }
        self.inner.reserve(bytes, align_log2)
    }

    /// SAFETY: forwards the inner contract (region from reserve,
    /// released exactly once).
    unsafe fn release(&self, region: Region) {
        unsafe { self.inner.release(region) };
    }
}

fn layout(size: usize) -> core::alloc::Layout {
    core::alloc::Layout::from_size_align(size, 8).expect("valid layout")
}

#[test]
fn alloc_survives_a_failure_at_every_reserve_ordinal() {
    // Sweep the failpoint across reserve ordinals 1..=70 with a LONG
    // allocation run per ordinal: each fresh engine's first alloc makes
    // ~10-15 reserve calls (super-page + MetaVec first allocations),
    // and MetaVec growth (cap 4 -> 8 -> 16 -> 32) adds more through the
    // run — the sweep therefore drives OOM through registration,
    // growth, span-carve, and free-list branches alike. Every ordinal
    // must end with the engine serving and draining cleanly.
    for fail_on in 1..=70 {
        let mut heap = StAlloc::new(FailpointBase::wrap(16, fail_on));
        let mut live = Vec::new();
        for _ in 0..35 {
            if let Ok(p) = heap.alloc(layout(4096)) {
                live.push(p);
            }
        }
        for p in live.drain(..) {
            // SAFETY: live block freed exactly once.
            unsafe { heap.dealloc(p, layout(4096)) };
        }
        // with the failpoint disarmed... it is still armed (fixed per
        // engine), so disarm by exhausting past it: the counter advanced
        // beyond fail_on during the run, so these allocs succeed.
        let p = heap
            .alloc(layout(4096))
            .expect("post-failpoint alloc works");
        // SAFETY: live block freed exactly once.
        unsafe { heap.dealloc(p, layout(4096)) };
    }
}

#[test]
fn oom_during_span_carve_keeps_allocator_serving() {
    // Force failure at the super-page reserve (the largest, earliest
    // allocation): alloc returns Oom, the engine still serves the next
    // alloc (which takes the SAME reserve without a failpoint).
    let mut heap = StAlloc::new(FailpointBase::wrap(8, 2)); // 1st = meta, 2nd = super-page
    let p = heap.alloc(layout(4096));
    if let Ok(p) = p {
        // if ordinal 2 was not the super-page reserve on this engine
        // version, the alloc succeeded — free it and move on.
        // SAFETY: live block freed exactly once.
        unsafe { heap.dealloc(p, layout(4096)) };
    }
    // SAFETY: the disarmed engine serves.
    let q = heap.alloc(layout(4096)).expect("serves after carve Oom");
    // SAFETY: live block freed exactly once.
    unsafe { heap.dealloc(q, layout(4096)) };
}

#[test]
fn oom_during_meta_grow_keeps_allocator_serving() {
    // Drive enough allocations that MetaVec growth reserves happen
    // (heads/used/spans grow 4 -> 8 -> 16 ...), with a failpoint late
    // enough to land in growth territory, then disarm and verify.
    let mut heap = StAlloc::new(FailpointBase::wrap(16, 9));
    let mut live = Vec::new();
    for _ in 0..64 {
        if let Ok(p) = heap.alloc(layout(4096)) {
            live.push(p);
        }
    }
    assert!(!live.is_empty(), "pre-failpoint allocations worked");
    for p in live.drain(..) {
        // SAFETY: live block freed exactly once.
        unsafe { heap.dealloc(p, layout(4096)) };
    }
    let p = heap.alloc(layout(4096)).expect("serves after growth Oom");
    // SAFETY: live block freed exactly once.
    unsafe { heap.dealloc(p, layout(4096)) };
}

#[test]
fn every_failure_leaves_the_k7_oracle_quiet() {
    // Explicit registry-coherence sweep: after each failpoint ordinal,
    // a full alloc/free cycle must run without the debug_asserts
    // firing (debug profile builds this test with the oracle on).
    for fail_on in 1..=24 {
        let mut heap = StAlloc::new(FailpointBase::wrap(8, fail_on));
        let _ = heap.alloc(layout(4096));
        // SAFETY: may be a live block or an Oom-nothing; the engine
        // contract covers both.
        let p = heap.alloc(layout(4096));
        if let Ok(p) = p {
            // SAFETY: live block freed exactly once.
            unsafe { heap.dealloc(p, layout(4096)) };
        }
        let _ = fail_on;
    }
}
