//! OOM-path and contract-violation coverage for the engine (targets the
//! uncovered branches filed in ROADMAP §12, 2026-12-19): tiny-backing
//! OOM injection with registration rollback, contract-violation frees
//! that must be silent no-ops, Display, and the diagnostics surface.

// Test ergonomics.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
#![allow(clippy::cast_possible_truncation)]

use core::sync::atomic::AtomicU8;

use alloc_core::base::StaticBase;
use alloc_st::{StAlloc, StError};

fn backing(mib: usize) -> &'static [AtomicU8] {
    let bytes = mib * 1024 * 1024;
    let layout = std::alloc::Layout::from_size_align(bytes, 2 * 1024 * 1024).expect("layout");
    // SAFETY: nonzero size; leaked for 'static.
    let p = unsafe { std::alloc::alloc_zeroed(layout) };
    assert!(!p.is_null());
    // SAFETY: live allocation of exactly this extent.
    unsafe { std::slice::from_raw_parts(p.cast::<AtomicU8>(), bytes) }
}

fn heap() -> StAlloc<StaticBase> {
    StAlloc::new(StaticBase::wrap(backing(8)).expect("wrap"))
}

fn layout(size: usize) -> core::alloc::Layout {
    core::alloc::Layout::from_size_align(size, 8).expect("valid layout")
}

#[test]
fn error_displays_out_of_memory() {
    assert_eq!(StError::Oom(0).to_string(), "out of memory");
    let cloned = StError::Oom(0);
    let _ = format!("{cloned:?}"); // Debug derive compiles + runs
}

#[test]
fn zst_dealloc_is_a_no_op() {
    let mut heap = heap();
    // SAFETY: dealloc of a ZST is defined as a no-op (dangling layout).
    unsafe {
        heap.dealloc(
            core::ptr::NonNull::new(8 as *mut u8).expect("nn"),
            layout(0),
        );
    };
}

#[test]
fn tiny_backing_exhausts_deterministically() {
    // A 3 MiB backing fits one super-page plus bookkeeping: the SECOND
    // super-page reserve fails → Oom propagates, and registration
    // rollback keeps the registry-parallel vectors coherent (the K7
    // oracle stays quiet after failure).
    let mut heap = StAlloc::new(StaticBase::wrap(backing(3)).expect("wrap"));
    let mut live = Vec::new();
    for _ in 0..8 {
        match heap.alloc(layout(4096)) {
            Ok(p) => live.push(p),
            Err(StError::Oom(_)) => break,
        }
    }
    assert!(!live.is_empty(), "first allocations succeed");
    // eventually Oom: the backing cannot supply a second super-page
    // (31 spans x 8 slots = 248 blocks of 4096 B max on one super-page)
    let mut saw_oom = false;
    for _ in 0..512 {
        match heap.alloc(layout(4096)) {
            Ok(p) => live.push(p),
            Err(StError::Oom(_)) => {
                saw_oom = true;
                break;
            }
        }
    }
    assert!(saw_oom, "deterministic exhaustion on a 3 MiB backing");
    // post-Oom the engine is still coherent: frees of the live set work
    for p in live.drain(..) {
        // SAFETY: live block freed exactly once.
        unsafe { heap.dealloc(p, layout(4096)) };
    }
    // and the recycled super-page serves again
    let again = heap.alloc(layout(4096)).expect("alloc after full drain");
    // SAFETY: live block freed exactly once.
    unsafe { heap.dealloc(again, layout(4096)) };
}

#[test]
fn contract_violation_frees_are_silent_noops() {
    let mut heap = heap();
    let p = heap.alloc(layout(4096)).expect("alloc");
    let addr = p.as_ptr().addr();

    // foreign address (inside no registered super-page): dropped
    // SAFETY: contract-violation probe; the engine must reject silently.
    unsafe {
        heap.dealloc(
            core::ptr::NonNull::new((1 << 30) as *mut u8).expect("nn"),
            layout(4096),
        );
    };

    // address INSIDE the super-page but not slot-0 of a live block:
    // slot arithmetic rejects it (state stays coherent)
    // SAFETY: contract-violation probe.
    unsafe {
        heap.dealloc(
            core::ptr::NonNull::new((addr + 17) as *mut u8).expect("nn"),
            layout(4096),
        );
    };

    // layout mismatch: class_for(size) disagrees with the span class
    // SAFETY: contract-violation probe.
    unsafe { heap.dealloc(p, layout(2048)) };

    // the original block is still live and freeable
    // SAFETY: live block freed exactly once.
    unsafe { heap.dealloc(p, layout(4096)) };
}

#[test]
fn remote_chain_contract_violations_stop_the_drain() {
    let mut heap = heap();
    let a = heap.alloc(layout(4096)).expect("alloc");
    let b = heap.alloc(layout(4096)).expect("alloc");
    // SAFETY: free live blocks through the local path (they are NOT
    // actually freed — the probes below run against live state).
    // Build probe chains with foreign / misaligned addresses; every
    // probe must stop the drain without corrupting live state.
    // SAFETY: contract-violation probes; engine stops on first invalid.
    unsafe { heap.free_remote_chain(1 << 30) }; // foreign super-page
    unsafe { heap.free_remote_chain(a.as_ptr().addr() + 9) }; // misaligned slot
                                                              // live blocks intact: both still freeable through the local path
                                                              // SAFETY: live blocks freed exactly once.
    unsafe { heap.dealloc(a, layout(4096)) };
    unsafe { heap.dealloc(b, layout(4096)) };
}

#[test]
fn diagnostics_surface_reports_inventory() {
    let mut heap = heap();
    // a small block first: super-pages are reserved lazily, so a heap
    // that only ever served dedicated regions has superpage_count() == 0
    let small = heap.alloc(layout(4096)).expect("alloc");
    let big = heap.alloc(layout(128 * 1024)).expect("dedicated region"); // > SPAN_BYTES
    assert_eq!(
        heap.superpage_count(),
        1,
        "the small alloc reserved one super-page"
    );
    let starts = heap.superpage_starts();
    assert_eq!(starts.len(), 1);
    let regions = heap.dedicated_regions();
    assert_eq!(
        regions.len(),
        1,
        "the > span allocation is a dedicated region"
    );
    heap.set_owner_tag(7);
    // SAFETY: live blocks freed exactly once.
    unsafe { heap.dealloc(small, layout(4096)) };
    unsafe { heap.dealloc(big, layout(128 * 1024)) };
    assert!(
        heap.dedicated_regions().is_empty(),
        "released with its block"
    );
}

#[test]
fn double_free_is_a_benign_cycle() {
    // Contract: free exactly once. A double free must not corrupt the
    // engine (the slot cycles back into the chain; the used counter
    // saturates at 0 rather than wrapping).
    let mut heap = heap();
    let p = heap.alloc(layout(4096)).expect("alloc");
    // SAFETY: first free is the legitimate one.
    unsafe { heap.dealloc(p, layout(4096)) };
    // SAFETY: contract-violation probe (second free).
    unsafe { heap.dealloc(p, layout(4096)) };
    // the allocator still serves and drains
    let q = heap.alloc(layout(4096)).expect("alloc after double free");
    // SAFETY: live block freed exactly once.
    unsafe { heap.dealloc(q, layout(4096)) };
}
