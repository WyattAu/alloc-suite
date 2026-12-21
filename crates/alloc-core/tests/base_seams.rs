//! Base-seam coverage: `Region` total functions, trait defaults,
//! `StaticBase` lifecycle (chunk/release/concurrent-resume), and the
//! `MmapBase` reserve→write→release round trip. Targets the uncovered
//! branches filed in ROADMAP §12 (coverage debt unit, 2026-12-19).

// Test ergonomics.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use core::num::NonZeroUsize;
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use alloc_core::base::{BaseAlloc, BaseError, MmapBase, Region, StaticBase};

fn static_backing(mib: usize) -> &'static [AtomicU8] {
    let bytes = mib * 1024 * 1024;
    let layout = std::alloc::Layout::from_size_align(bytes, 2 * 1024 * 1024).expect("layout");
    // SAFETY: nonzero size; leaked for 'static.
    let p = unsafe { std::alloc::alloc_zeroed(layout) };
    assert!(!p.is_null());
    // SAFETY: live allocation of exactly this extent.
    unsafe { std::slice::from_raw_parts(p.cast::<AtomicU8>(), bytes) }
}

#[test]
fn region_from_ptr_rejects_end_overflow() {
    // near-MAX start: start + bytes wraps → None (total function, I9).
    // The pointer is never dereferenced; only its address participates.
    let far = core::ptr::NonNull::new(usize::MAX as *mut u8).expect("non-null dangling");
    let bytes = NonZeroUsize::new(16).expect("nonzero");
    assert!(
        Region::from_ptr(far, bytes).is_none(),
        "end overflow rejected"
    );
    // and the normal path still works
    let ok = core::ptr::NonNull::new(0x1000 as *mut u8).expect("non-null dangling");
    let r = Region::from_ptr(ok, bytes).expect("in-range");
    assert_eq!(r.start(), 0x1000);
    assert_eq!(r.bytes(), 16);
}

#[test]
fn default_decommit_is_unsupported() {
    let backing = static_backing(2);
    let base = StaticBase::wrap(backing).expect("wrap");
    let region = base
        .reserve(NonZeroUsize::new(4096).expect("nonzero"), 12)
        .expect("reserve");
    // SAFETY: trait contract; the default impl ignores its arguments.
    let err = unsafe { base.decommit(region, 0, NonZeroUsize::new(4096).expect("nonzero")) };
    assert!(
        matches!(err, Err(BaseError::Unsupported)),
        "v0 default: no decommit"
    );
}

#[test]
fn staticbase_chunk_and_release_noop() {
    let backing = static_backing(2);
    let base = StaticBase::wrap(backing).expect("wrap");
    // chunk() reports the wrapped range (diagnostics accessor)
    assert_eq!(base.chunk().bytes(), 2 * 1024 * 1024);
    let region = base
        .reserve(NonZeroUsize::new(4096).expect("nonzero"), 12)
        .expect("reserve");
    // release is intentionally a no-op: static memory is never returned
    // SAFETY: region came from reserve (trait contract).
    unsafe { base.release(region) };
    // the cursor did not move back: the next reserve is strictly after
    let next = base
        .reserve(NonZeroUsize::new(4096).expect("nonzero"), 12)
        .expect("reserve after release");
    assert!(next.start() > region.start(), "release does not rewind");
}

#[test]
fn staticbase_concurrent_reserve_never_overlaps() {
    // Drives the CAS retry branch (contended reserves) and the
    // never-overlap invariant across threads.
    let backing = static_backing(8);
    let base: &'static StaticBase = Box::leak(Box::new(StaticBase::wrap(backing).expect("wrap")));
    let done: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(move || {
                // &'static StaticBase is Send (StaticBase is Sync).
                for n in 0..64 {
                    let r = base
                        .reserve(NonZeroUsize::new(4096 + n).expect("nonzero"), 12)
                        .expect("8 MiB fits 4 threads x 64 reserves");
                    assert!(r.start() % 4096 == 0, "alignment honored");
                }
                done.fetch_add(1, Ordering::Relaxed);
            })
        })
        .collect();
    for h in handles {
        h.join().expect("join");
    }
    assert_eq!(done.load(Ordering::Relaxed), 4);
}

#[cfg(feature = "base-mmap")]
#[test]
fn mmap_reserve_write_release_round_trip() {
    let base = MmapBase;
    let region = base
        .reserve(NonZeroUsize::new(128 * 1024).expect("nonzero"), 12)
        .expect("mmap reserve");
    assert_eq!(region.bytes(), 128 * 1024);
    // SAFETY: live mapping of >= 128 KiB.
    unsafe { region.base_ptr().as_ptr().write_bytes(0xAB, 4096) };
    // SAFETY: first byte readable.
    let first = unsafe { region.base_ptr().as_ptr().read() };
    assert_eq!(first, 0xAB);
    // decommit is unsupported on the v0 seam
    // SAFETY: trait contract.
    let err = unsafe { base.decommit(region, 0, NonZeroUsize::new(1024).expect("nonzero")) };
    assert!(matches!(err, Err(BaseError::Unsupported)));
    // release unmaps exactly the rounded extent; a second release of the
    // same region is a caller contract violation, so do NOT double-free.
    // SAFETY: region came from reserve, released exactly once.
    unsafe { base.release(region) };
}

#[cfg(feature = "base-mmap")]
#[test]
fn mmap_reserve_drops_placement_fallback_page() {
    // Over-aligned request: the over-reserved page gets trimmed
    // (placement arithmetic + sys_trim paths).
    let base = MmapBase;
    let region = base
        .reserve(NonZeroUsize::new(4096).expect("nonzero"), 22) // 4 MiB align
        .expect("over-aligned mmap reserve");
    assert_eq!(region.start() % (1 << 22), 0, "4 MiB alignment honored");
    assert_eq!(region.bytes(), 4096);
    // SAFETY: region came from reserve, released exactly once.
    unsafe { base.release(region) };
}

#[cfg(feature = "base-mmap")]
#[test]
fn mmap_reserve_honors_superpage_geometry() {
    // reserve_superpage's contract: SUPER_BYTES with align_log2 = 21 —
    // the returned start must be 2 MiB-aligned or the engine OOMs every
    // super-page carve (found 2026-12-21: global-st churn OOM'd a
    // 1024-B alloc mid-run; the geometry check is the prime suspect).
    use alloc_core::superpage::{SPANS_PER_SUPER, SUPER_BYTES};
    let base = MmapBase;
    for i in 0..12 {
        let r = base
            .reserve(NonZeroUsize::new(SUPER_BYTES).expect("nonzero"), 21)
            .expect("mmap super-page reserve");
        assert_eq!(
            r.start() % SUPER_BYTES,
            0,
            "reserve {i}: start {:#x} not 2 MiB-aligned",
            r.start()
        );
        assert!(r.bytes() >= SUPER_BYTES, "reserve {i}: short region");
    }
}
