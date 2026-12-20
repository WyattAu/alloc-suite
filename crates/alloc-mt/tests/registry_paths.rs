//! `Registry`-path coverage: ZST no-op, dedicated-region cross-heap
//! free (the bookkeeping slow route), sticky-ticket binding, and
//! repeated sync dedup. Targets the uncovered branches filed in ROADMAP §12
//! (coverage debt, 2026-12-19). The Registry's public API is narrow by
//! design (`alloc`/`dealloc`/`my_heap`/`superpage_count`), so these drive the
//! internal routes behaviorally.

// Test ergonomics.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
#![allow(clippy::cast_possible_truncation)]

use core::sync::atomic::{AtomicU8, Ordering};

use alloc_core::base::StaticBase;
use alloc_mt::Registry;

fn backing(mib: usize) -> &'static [AtomicU8] {
    let bytes = mib * 1024 * 1024;
    let layout = std::alloc::Layout::from_size_align(bytes, 2 * 1024 * 1024).expect("layout");
    // SAFETY: nonzero size; leaked for 'static.
    let p = unsafe { std::alloc::alloc_zeroed(layout) };
    assert!(!p.is_null());
    // SAFETY: live allocation of exactly this extent.
    unsafe { std::slice::from_raw_parts(p.cast::<AtomicU8>(), bytes) }
}

fn two_heap_registry() -> Registry<StaticBase> {
    Registry::with_heaps(|_| StaticBase::wrap(backing(4)).expect("wrap"), 2)
}

fn leaked_two_heap_registry() -> &'static Registry<StaticBase> {
    Box::leak(Box::new(two_heap_registry()))
}

#[test]
fn registry_zst_dealloc_is_a_no_op() {
    let reg = two_heap_registry();
    // SAFETY: ZST dealloc is defined as a no-op.
    unsafe {
        reg.dealloc(
            core::ptr::NonNull::new(16 as *mut u8).expect("nn"),
            core::alloc::Layout::from_size_align(0, 8).expect("layout"),
        );
    };
}

#[test]
fn sticky_tickets_bind_distinct_heaps() {
    let reg = leaked_two_heap_registry();
    let mine = reg.my_heap();
    let next = {
        std::thread::spawn(move || {
            let first = reg.my_heap();
            let again = reg.my_heap();
            assert_eq!(first, again, "sticky within one thread");
            first
        })
        .join()
        .expect("join")
    };
    assert_ne!(mine, next, "round-robin tickets bind distinct heaps");
    assert!(mine < 2 && next < 2);
}

#[test]
fn dedicated_region_frees_through_the_slow_route() {
    // Large (> span) allocations carve dedicated regions from the base;
    // their frees skip the span-meta fast route and resolve through the
    // bookkeeping scan. Driving alloc→dealloc on DIFFERENT threads also
    // exercises the cross-heap release path.
    let reg = leaked_two_heap_registry();
    let layout = core::alloc::Layout::from_size_align(256 * 1024, 16).expect("layout");
    let big = reg.alloc(layout).expect("dedicated alloc");
    let big_addr = big.as_ptr().addr();
    assert_eq!(
        reg.dedicated_region_count(),
        1,
        "the dedicated region is registered in bookkeeping"
    );

    // SAFETY: live dedicated allocation; freed exactly once, from a
    // different thread (different sticky heap when tickets differ). The
    // thread rebuilds the pointer from the address: the dealloc path
    // matches by ADDRESS and re-derives provenance from the registry.
    let h = std::thread::spawn(move || {
        let rebuilt = core::ptr::NonNull::new(big_addr as *mut u8).expect("addr non-null");
        // SAFETY: same contract, foreign thread.
        unsafe { reg.dealloc(rebuilt, layout) };
        reg.my_heap()
    })
    .join()
    .expect("join");
    let _ = h;

    // the slow route FIRED: the bookkeeping entry was swap-removed
    assert_eq!(
        reg.dedicated_region_count(),
        0,
        "foreign dedicated free removed the bookkeeping entry"
    );
    // the region is gone from bookkeeping: the same size allocates
    // cleanly again
    let again = reg.alloc(layout).expect("re-alloc after dedicated free");
    // SAFETY: live allocation freed exactly once.
    unsafe { reg.dealloc(again, layout) };
}

#[test]
fn repeated_sync_dedups_inventory() {
    // Every alloc syncs this heap's inventory; repeated syncs of the
    // same super-page start must dedup (no double registration).
    let reg = leaked_two_heap_registry();
    let layout = core::alloc::Layout::from_size_align(64, 8).expect("layout");
    let mut blocks = Vec::new();
    for _ in 0..64 {
        blocks.push(reg.alloc(layout).expect("alloc"));
    }
    // allocations all live in heap 0's single super-page (64 x 64 B);
    // repeated syncs happened per-alloc
    assert_eq!(reg.superpage_count(), 1, "one heap, one super-page");
    // free half from THIS heap...
    for (i, b) in blocks.iter().enumerate() {
        if i % 2 == 0 {
            // SAFETY: live block freed exactly once.
            unsafe { reg.dealloc(*b, layout) };
        }
    }
    // ...half from the other heap's thread (addresses only cross the
    // boundary; the engine re-derives provenance from its registry)
    let addrs: Vec<usize> = blocks
        .iter()
        .skip(1)
        .step_by(2)
        .map(|b| b.as_ptr().addr())
        .collect();
    // SAFETY: live blocks freed exactly once, foreign thread.
    let h = std::thread::spawn(move || {
        for addr in &addrs {
            let p = core::ptr::NonNull::new(*addr as *mut u8).expect("addr non-null");
            // SAFETY: live block freed exactly once.
            unsafe { reg.dealloc(p, layout) };
        }
        reg.superpage_count()
    })
    .join()
    .expect("join");
    assert_eq!(h, 1, "no phantom registrations");
    // the owner's next alloc drained any chain and serves the same span
    let after = reg.alloc(layout).expect("alloc after mixed frees");
    // SAFETY: live block freed exactly once.
    unsafe { reg.dealloc(after, layout) };
}

#[test]
fn atomic_ordering_smoke() {
    // Cheap link check: the test binary drives AtomicU8/AtomicUsize the
    // same way the engine does.
    let a = AtomicU8::new(7);
    assert_eq!(a.load(Ordering::Acquire), 7);
}

#[test]
fn owner_drains_a_multi_node_chain() {
    // Four blocks freed from a foreign heap chain onto the owner; the
    // owner's next alloc drains the whole multi-node chain and every
    // block is reusable afterwards.
    let reg = leaked_two_heap_registry();
    let layout = core::alloc::Layout::from_size_align(4096, 8).expect("layout");
    let mut addrs = Vec::new();
    for _ in 0..4 {
        let p = reg.alloc(layout).expect("alloc on owner heap");
        addrs.push(p.as_ptr().addr());
    }
    // SAFETY: live blocks; foreign frees chain-queue to the owner.
    std::thread::spawn(move || {
        for addr in &addrs {
            let p = core::ptr::NonNull::new(*addr as *mut u8).expect("addr non-null");
            // SAFETY: live block freed exactly once.
            unsafe { reg.dealloc(p, layout) };
        }
    })
    .join()
    .expect("foreign frees join");
    // the owner drains the 4-node chain here, then serves fresh blocks
    for _ in 0..4 {
        let p = reg.alloc(layout).expect("alloc after drain");
        // SAFETY: live block freed exactly once.
        unsafe { reg.dealloc(p, layout) };
    }
}

#[cfg(feature = "mmap")]
#[test]
fn mmap_registry_constructs_and_serves() {
    let reg: Registry<alloc_core::base::MmapBase> = Registry::mmap(2);
    let layout = core::alloc::Layout::from_size_align(4096, 8).expect("layout");
    let p = reg.alloc(layout).expect("mmap registry alloc");
    // SAFETY: live block freed exactly once.
    unsafe { reg.dealloc(p, layout) };
}
