//! `#[global_allocator]` wrapper (feature `global`): `GlobalStAlloc`
//! over `MmapBase`, const-initialized (no lazy init cost).
//!
//! **Contract: single-threaded programs only.** The `Sync` impl exists
//! because `#[global_allocator]` structurally requires it; the safety
//! argument rests on the single-thread discipline, not on locking.
//! Multithreaded programs wait for alloc-mt (S2). This makes
//! `GlobalStAlloc` correct today for: single-threaded services,
//! deterministic replay, and correctness bring-up.

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ptr;

use alloc_core::base::MmapBase;

use crate::StAlloc;

// the `global` feature opts the crate into std linking (GlobalAlloc is
// core, but the ecosystem expectation for a global allocator binary is
// std-linked)
extern crate std;

/// Process-global single-threaded allocator over `MmapBase`.
pub struct GlobalStAlloc;

impl GlobalStAlloc {
    /// Heap diagnostics `(superpages, span registry entries)`.
    ///
    /// # Safety
    /// Single-threaded contract (see type docs): must not race with
    /// allocation.
    #[allow(unsafe_code)] // reads the heap under the documented contract
    pub unsafe fn stats() -> (usize, usize) {
        // SAFETY: single-threaded contract; no concurrent access exists.
        let heap = unsafe { &*HEAP.0.get() };
        (heap.superpage_count(), heap.span_count())
    }
}

/// Heap-by-design: the allocator lives for the process lifetime. The
/// wrapper exists solely to carry the Sync contract.
struct GlobalHeap(UnsafeCell<StAlloc<MmapBase>>);

// SAFETY: all access goes through `.0.get()` under the single-threaded
// contract documented on `GlobalStAlloc` — no concurrent access is
// permitted by that contract, so no data race can occur while it holds.
#[allow(unsafe_code)] // ADR-0011: the Sync impl IS the contract statement
unsafe impl Sync for GlobalHeap {}

static HEAP: GlobalHeap = GlobalHeap(UnsafeCell::new(StAlloc::new(MmapBase)));

// SAFETY: all access goes through `HEAP.get()` under the single-threaded
// contract documented on the type — no concurrent access is permitted by
// that contract, so no data race can occur while it holds.
#[allow(unsafe_code)] // ADR-0011: the Sync impl IS the contract statement
unsafe impl Sync for GlobalStAlloc {}

// SAFETY: delegation to StAlloc::alloc/dealloc; the GlobalAlloc contract
// (matching layout, no double-free, single-threaded) is the caller's.
#[allow(unsafe_code)] // the GlobalAlloc impl itself
unsafe impl GlobalAlloc for GlobalStAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: single-threaded contract (type docs); heap is always
        // initialized (const static).
        unsafe {
            let heap = &mut *HEAP.0.get();
            match heap.alloc(layout) {
                Ok(p) => p.as_ptr(),
                Err(_) => {
                    // Corruption diagnostic: the CHAIN-CORRUPT guard
                    // (alloc_small) records the divergence values here
                    // before failing — surface them on the abort path,
                    // where no_std's silent return would lose them.
                    if crate::DIAG_COUNT.load(core::sync::atomic::Ordering::Relaxed) > 0 {
                        std::eprintln!(
                            "CHAIN-CORRUPT sid {} head {} cs {} sp {} (events {})",
                            crate::DIAG_SID.load(core::sync::atomic::Ordering::Relaxed),
                            crate::DIAG_HEAD.load(core::sync::atomic::Ordering::Relaxed),
                            crate::DIAG_CS.load(core::sync::atomic::Ordering::Relaxed),
                            crate::DIAG_SP.load(core::sync::atomic::Ordering::Relaxed),
                            crate::DIAG_COUNT.load(core::sync::atomic::Ordering::Relaxed),
                        );
                    }
                    if crate::DIAG_OOM_SUPERPAGE.load(core::sync::atomic::Ordering::Relaxed) > 0 {
                        std::eprintln!(
                            "SUPERPAGE-RESERVE-FAILURES {} (last reserve err class {})",
                            crate::DIAG_OOM_SUPERPAGE.load(core::sync::atomic::Ordering::Relaxed),
                            crate::DIAG_LAST_RESERVE_ERR
                                .load(core::sync::atomic::Ordering::Relaxed),
                        );
                    }
                    ptr::null_mut()
                }
            }
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: single-threaded contract (type docs).
        unsafe {
            if let Some(p) = ptr::NonNull::new(ptr) {
                let heap = &mut *HEAP.0.get();
                heap.dealloc(p, layout);
            }
        }
    }
}
