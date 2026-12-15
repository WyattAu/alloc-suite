//! `MmapBase` end-to-end (unix only, ADR-0007 seam validation).
//!
//! These tests touch memory through raw pointers — the only place in the
//! suite where a Region handle is proven dereferenceable end-to-end.
//! Scoped `unsafe` with SAFETY comments; counted in the ADR-0007 budget.

#![cfg(all(unix, feature = "base-mmap", not(miri)))]

// Test ergonomics: expect/panic are the assertion mechanism in tests;
// the workspace denies them for library code only.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use core::num::NonZeroUsize;

use alloc_core::base::{BaseAlloc, MmapBase};

/// End-to-end: reserve a 2 MiB-aligned super-page, verify zeroing (I10),
/// touch first and last bytes, release.
/// Test helper: `NonZeroUsize::new` unwrapped (test-file allow covers expect).
fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).expect("test constants are nonzero")
}
#[test]
fn mmap_reserve_touch_release() {
    let base = MmapBase;
    let r = base
        .reserve(nz(2 * 1024 * 1024), 21) // 2 MiB align
        .expect("mmap reservation succeeds");
    assert_eq!(r.bytes(), 2 * 1024 * 1024);
    assert_eq!(r.start() % (2 * 1024 * 1024), 0, "2 MiB aligned");

    // SAFETY: r is live (reserved above, not yet released); the region
    // is zero-initialized per I10 (MAP_ANONYMOUS) — this is exactly the
    // claim the seam makes, so the test verifies it directly.
    unsafe {
        let p = r.start() as *mut u8;
        assert_eq!(*p, 0, "I10: fresh reservations read zero");
        *p = 0xAB;
        assert_eq!(*p, 0xAB, "write survives");
        let last = r.start() + r.bytes() - 1;
        assert_eq!(*(last as *mut u8), 0, "I10: last byte also zero");
        *(last as *mut u8) = 0xCD;
        assert_eq!(*(last as *mut u8), 0xCD);
    }
    // SAFETY: single release of a live region from this backend.
    unsafe { base.release(r) };
}

#[test]
fn mmap_alignment_variants() {
    let base = MmapBase;
    for align_log2 in [12, 16, 21] {
        let r = base
            .reserve(nz(8192), align_log2)
            .unwrap_or_else(|e| panic!("align 2^{align_log2} reserve failed: {e:?}"));
        assert_eq!(r.start() % (1 << align_log2), 0, "aligned start");
        // SAFETY: live region; single-byte touch to force a page fault.
        unsafe {
            *(r.start() as *mut u8) = 1;
        }
        // SAFETY: live region; single release.
        unsafe { base.release(r) };
    }
}

#[test]
fn mmap_refuses_out_of_budget_alignment() {
    let base = MmapBase;
    assert_eq!(
        base.reserve(nz(8), 26),
        Err(alloc_core::base::BaseError::Unsupported),
        "ADR-0007: beyond MAX_ALIGN_LOG2 is Unsupported, not a bad map"
    );
}
