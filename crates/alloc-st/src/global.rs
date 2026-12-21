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

/// Op ring (defect #8 probe): last 64 (op, size, align, ptr-lo) tuples.
/// op: 1 = alloc, 2 = `alloc_zeroed`, 3 = dealloc. `ptr_lo` distinguishes
/// blocks; full ptrs are reconstructible from the same allocation.
pub struct OpRing {
    op: [core::sync::atomic::AtomicU32; 64],
    size: [core::sync::atomic::AtomicU32; 64],
    align: [core::sync::atomic::AtomicU32; 64],
    ptr_lo: [core::sync::atomic::AtomicU32; 64],
    idx: core::sync::atomic::AtomicUsize,
}

impl OpRing {
    const fn new() -> Self {
        Self {
            op: [const { core::sync::atomic::AtomicU32::new(0) }; 64],
            size: [const { core::sync::atomic::AtomicU32::new(0) }; 64],
            align: [const { core::sync::atomic::AtomicU32::new(0) }; 64],
            ptr_lo: [const { core::sync::atomic::AtomicU32::new(0) }; 64],
            idx: core::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn record(&self, op: u32, layout: Layout, ptr: usize) {
        let i = self.idx.fetch_add(1, core::sync::atomic::Ordering::Relaxed) % 64;
        // proven bound: i < 64; u32 truncation is the probe convention
        // (the ptr-lo word is the discriminator, not an address).
        #[allow(clippy::indexing_slicing, clippy::cast_possible_truncation)]
        {
            self.op[i].store(op, core::sync::atomic::Ordering::Relaxed);
            self.size[i].store(layout.size() as u32, core::sync::atomic::Ordering::Relaxed);
            self.align[i].store(layout.align() as u32, core::sync::atomic::Ordering::Relaxed);
            self.ptr_lo[i].store(ptr as u32, core::sync::atomic::Ordering::Relaxed);
        }
    }

    /// (op, size, align, `ptr_lo`) at entry `i`.
    #[must_use]
    pub fn get(&self, i: usize) -> (u32, u32, u32, u32) {
        // proven bound: i < 64
        #[allow(clippy::indexing_slicing)]
        (
            self.op[i].load(core::sync::atomic::Ordering::Relaxed),
            self.size[i].load(core::sync::atomic::Ordering::Relaxed),
            self.align[i].load(core::sync::atomic::Ordering::Relaxed),
            self.ptr_lo[i].load(core::sync::atomic::Ordering::Relaxed),
        )
    }

    /// Total recorded ops.
    #[must_use]
    pub fn count(&self) -> usize {
        self.idx.load(core::sync::atomic::Ordering::Relaxed)
    }
}

static OP_RING: OpRing = OpRing::new();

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
                Ok(p) => {
                    OP_RING.record(1, layout, p.as_ptr().addr());
                    p.as_ptr()
                }
                Err(e) => {
                    std::eprintln!(
                        "ALLOC-OOM {e:?} (layout {} align {})",
                        layout.size(),
                        layout.align()
                    );
                    #[cfg(feature = "diag-ring")]
                    std::eprintln!(
                        "SHADOW double_alloc={} double_free={} last_addr={:#x} kind={}",
                        crate::SHADOW
                            .double_alloc
                            .load(core::sync::atomic::Ordering::Relaxed),
                        crate::SHADOW
                            .double_free
                            .load(core::sync::atomic::Ordering::Relaxed),
                        crate::SHADOW
                            .last_addr
                            .load(core::sync::atomic::Ordering::Relaxed),
                        crate::SHADOW
                            .last_kind
                            .load(core::sync::atomic::Ordering::Relaxed),
                    );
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
                        // op-ring dump: the last 64 engine ops before the
                        // corruption — the replay recipe (defect #8)
                        let n = OP_RING.count();
                        let start = n.saturating_sub(64);
                        for i in start..n {
                            let (op, size, align, lo) = OP_RING.get(i % 64);
                            std::eprintln!(
                                "  op[{i}] op{op} size={size} align={align} ptr_lo={lo:#x}"
                            );
                        }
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
