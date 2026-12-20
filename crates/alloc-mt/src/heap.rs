//! Thread→heap registry and the multithreaded allocator front-end.
//!
//! Design (S2.01):
//! - `n` private [`StAlloc`] engines, one per heap ordinal; block memory
//!   never crosses heaps (each super-page belongs to exactly one heap).
//! - Threads bind to a heap ordinal on first use (round-robin ticket,
//!   sticky for the thread's lifetime).
//! - Frees of *foreign* blocks use the **addr-chain owner queue**: the
//!   block's first `usize` bytes store the chain pointer (every served
//!   block is ≥ 8 bytes = one `usize`), producers CAS the chain head,
//!   the owner drains and completes the frees through
//!   [`StAlloc::free_remote_chain`] — no layout reconstruction needed,
//!   the span meta already knows the class.
//! - Undrained chains live until process end (documented; background
//!   purge is S3's decommit policy).
//!
//! Locking: engine fast paths are lock-free per owner ordinal. The
//! bookkeeping vectors (super-page ownership, dedicated regions) sit
//! behind a `Mutex` touched only on registration/decommission (rare).
//!
//! Concurrency contract: engines are touched only by threads bound to
//! their ordinal — the chain heads are the only lock-free shared state.
//! Sharing the registry across more live threads than heaps is a
//! contract violation (document at construction).
//!
//! `unsafe` is confined to engine derefs under the owner-ordinal
//! contract (ADR-0011 family).

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use alloc_core::base::{BaseAlloc, MmapBase};
use alloc_st::StAlloc;
use alloc_st::StError as AllocError;
use core::ptr::{self, NonNull};

struct HeapSlot<B> {
    engine: UnsafeCell<StAlloc<B>>,
    chain: AtomicUsize,
    /// Last super-page count seen at sync — bookkeeping lock is taken
    /// only when the count changes.
    synced_pages: AtomicUsize,
    /// Last dedicated-region count seen at sync (the pages-only gate
    /// skipped dedicated-region registration forever — see `sync()`).
    synced_dedicated: AtomicUsize,
}

/// The multithreaded allocator front-end over `MmapBase`.
pub struct Registry<B = MmapBase> {
    heaps: Vec<HeapSlot<B>>,
    /// Bookkeeping touched on registration/decommission only.
    bookkeeping: Mutex<Bookkeeping>,
    next_ticket: AtomicUsize,
}

#[derive(Default)]
struct Bookkeeping {
    /// (super-page start, owning heap ordinal).
    superowners: Vec<(usize, usize)>,
    /// Dedicated regions and their owning heap ordinal.
    dedicated: Vec<(alloc_core::base::Region, usize)>,
}

// SAFETY: HeapSlot's UnsafeCell engine is accessed only by threads bound
// to its ordinal (single-owner contract); chain is an atomic. The
// bookkeeping Mutex serializes registration.
#[allow(unsafe_code)] // ADR-0011 family: the sharing contract
unsafe impl<B: BaseAlloc> Sync for HeapSlot<B> {}

// SAFETY: the same single-owner contract as HeapSlot's Sync: engines are
// touched only by their bound ordinal through &self methods; SpanInfo's
// raw pointer is a provenance handle (never dereferenced directly).
#[allow(unsafe_code)] // ADR-0011 family: the sharing contract
unsafe impl<B: BaseAlloc> Send for Registry<B> {}
#[allow(unsafe_code)] // ADR-0011 family
unsafe impl<B: BaseAlloc> Sync for Registry<B> {}

impl<B: BaseAlloc> Registry<B> {
    /// Build a registry with `n` heaps (n ≥ 1, n ≥ live thread count).
    /// `base` builds one base per heap; memory reserves lazily.
    #[must_use]
    pub fn with_heaps(base: impl Fn(usize) -> B, n: usize) -> Self {
        let n = n.max(1);
        let mut heaps = Vec::with_capacity(n);
        for i in 0..n {
            let engine = StAlloc::new(base(i));
            #[allow(clippy::cast_possible_truncation)] // heap count ≤ u32::MAX by contract
            engine.set_owner_tag(i as u32);
            heaps.push(HeapSlot {
                engine: UnsafeCell::new(engine),
                chain: AtomicUsize::new(usize::MAX),
                synced_pages: AtomicUsize::new(0),
                synced_dedicated: AtomicUsize::new(0),
            });
        }
        Self {
            heaps,
            bookkeeping: Mutex::new(Bookkeeping::default()),
            next_ticket: AtomicUsize::new(0),
        }
    }

    /// The calling thread's heap ordinal (sticky: first call assigns,
    /// later calls return the same ordinal).
    #[must_use]
    pub fn my_heap(&self) -> usize {
        thread_local! {
            static ORD: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
        }
        ORD.with(|c| {
            let v = c.get();
            if v != usize::MAX {
                return v;
            }
            let assigned =
                self.next_ticket.fetch_add(1, Ordering::Relaxed) % self.heaps.len().max(1);
            c.set(assigned);
            assigned
        })
    }

    /// Allocate on the calling thread's heap; syncs the ownership
    /// bookkeeping (new super-pages / dedicated regions from this heap's
    /// engine) and drains the owner chain first.
    ///
    /// # Errors
    /// [`AllocError`] when the heap is exhausted.
    #[allow(unsafe_code)] // ADR-0011: owner-ordinal engine access
    pub fn alloc(&self, layout: core::alloc::Layout) -> Result<NonNull<u8>, AllocError> {
        let mine = self.my_heap();
        self.drain(mine);
        self.sync(mine);
        let _ = &self.bookkeeping;
        // proven bound: mine < heaps.len() (my_heap mods by it)
        #[allow(clippy::indexing_slicing)]
        let slot = &self.heaps[mine];
        // SAFETY: the engine is touched only by its owner ordinal
        // (single-owner contract; this thread holds it now).
        let res = unsafe { (*slot.engine.get()).alloc(layout) };
        // Post-alloc sync: a dedicated region (or super-page) created by
        // THIS alloc registers immediately — otherwise a block that is
        // foreign-freed before any further owner alloc leaks silently
        // (the bookkeeping scan would miss it).
        if res.is_ok() {
            self.sync(mine);
        }
        res
    }

    /// Free a previous allocation. Local blocks free directly; foreign
    /// blocks are chain-queued to their owner.
    ///
    /// # Safety
    /// `ptr` must be a live allocation from this registry (matching
    /// layout, not double-freed).
    #[allow(unsafe_code)] // ADR-0011 family: engine access + chain write
    pub unsafe fn dealloc(&self, ptr: NonNull<u8>, layout: core::alloc::Layout) {
        if layout.size() == 0 {
            return;
        }
        let addr = ptr.as_ptr().addr();

        // Fast route: the block's span meta carries the owner tag stamped
        // at carve (`reserved[1]`). The meta lives in the SAME super-page
        // allocation as the block (I6), so the live block pointer provides
        // provenance for the meta read — no locks, no bookkeeping.
        let meta_ptr = ptr
            .as_ptr()
            .with_addr(alloc_core::superpage::meta_addr(addr));
        // SAFETY: meta_addr(addr) is inside the same super-page allocation
        // as addr; reading 32 B there is in-bounds (I6) — for a dedicated
        // region the read lands in the region itself and the validation
        // below will fail, routing to the slow path.
        let meta =
            unsafe { ptr::read_unaligned(meta_ptr.cast::<alloc_core::superpage::SpanMeta>()) };
        if meta.state == alloc_core::superpage::SpanState::Active as u32
            && (meta.reserved[1] as usize) < self.heaps.len()
        {
            let owner = meta.reserved[1] as usize;
            let mine = self.my_heap();
            if owner == mine {
                #[allow(clippy::indexing_slicing)]
                let slot = &self.heaps[mine];
                // SAFETY: live local allocation, matching layout.
                unsafe { (*slot.engine.get()).dealloc(ptr, layout) };
                return;
            }
            // remote: chain-queue to the owner (block's first usize bytes
            // are ours while allocated; owner frees after read).
            // SAFETY: addr ≥ 8 bytes (smallest class); provenance = ptr.
            unsafe { ptr::write_unaligned(ptr.as_ptr().cast::<usize>(), usize::MAX) };
            #[allow(clippy::indexing_slicing)]
            let slot = &self.heaps[owner];
            let mut head = slot.chain.load(Ordering::Acquire);
            loop {
                // SAFETY: queue representation; owner frees after read.
                unsafe { ptr::write_unaligned(ptr.as_ptr().cast::<usize>(), head) };
                match slot.chain.compare_exchange_weak(
                    head,
                    addr,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(_) => return,
                    Err(now) => head = now,
                }
            }
        }

        // Slow routes: dedicated regions (bookkeeping lock) — a block
        // whose meta read failed validation; or unregistered (caller
        // contract violation, dropped).
        let dedicated_free = {
            let mut bk = self
                .bookkeeping
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            bk.dedicated
                .iter()
                .position(|(r, _)| r.contains(addr))
                .map(|p| {
                    // proven bound: p < dedicated.len()
                    #[allow(clippy::indexing_slicing)]
                    bk.dedicated.swap_remove(p)
                })
        };
        if let Some((region, owner)) = dedicated_free {
            #[allow(clippy::indexing_slicing)]
            let slot = &self.heaps[owner];
            // SAFETY: region came from this heap's engine.reserve, is
            // live, freed exactly once (removed from bookkeeping above).
            unsafe { (*slot.engine.get()).dealloc(ptr, layout) };
            let _ = region;
        }
    }

    /// Sync this heap's engine inventory (super-page starts, dedicated
    /// regions) into the ownership bookkeeping. Registration is rare
    /// (once per new region); the lock serializes concurrent syncs and is
    /// gated on the engine's super-page count (lock-free early-out).
    #[allow(unsafe_code)] // ADR-0011: owner-ordinal engine read
    fn sync(&self, mine: usize) {
        // proven bound: mine < heaps.len()
        #[allow(clippy::indexing_slicing)]
        let slot = &self.heaps[mine];
        // SAFETY: owner-ordinal engine access (single-owner contract).
        // The gate tracks BOTH inventories: a dedicated region created
        // without a new super-page never bumps `superpage_count`, and
        // the old pages-only early-out skipped its registration forever
        // (silent leak on foreign dedicated frees — found 2026-12-20 by
        // the coverage pass's observation hook).
        let count = unsafe { (*slot.engine.get()).superpage_count() };
        let dcount = unsafe { (*slot.engine.get()).dedicated_region_count() };
        if slot.synced_pages.load(Ordering::Acquire) == count
            && slot.synced_dedicated.load(Ordering::Acquire) == dcount
        {
            return;
        }
        let (starts, dedics) = unsafe {
            let e = &mut *slot.engine.get();
            (e.superpage_starts(), e.dedicated_regions())
        };
        let mut bk = self
            .bookkeeping
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for st in starts {
            if bk.superowners.iter().all(|(s, _)| *s != st) {
                bk.superowners.push((st, mine));
            }
        }
        for r in dedics {
            if bk.dedicated.iter().all(|(r2, _)| r2.start() != r.start()) {
                bk.dedicated.push((r, mine));
            }
        }
        slot.synced_pages.store(count, Ordering::Release);
        slot.synced_dedicated.store(dcount, Ordering::Release);
    }

    /// Owner-side drain: completes queued frees on heap `ordinal`.
    #[allow(unsafe_code)] // ADR-0011: owner-ordinal engine access
    fn drain(&self, ordinal: usize) {
        // proven bound: ordinal < heaps.len()
        #[allow(clippy::indexing_slicing)]
        let slot = &self.heaps[ordinal];
        let head = slot.chain.swap(usize::MAX, Ordering::AcqRel);
        if head != usize::MAX {
            // SAFETY: chain members are live small-block allocations from
            // this heap (queued via dealloc's remote path, exactly once).
            unsafe { (*slot.engine.get()).free_remote_chain(head) };
        }
    }

    /// Dedicated regions registered across all heaps (diagnostics; a
    /// foreign-thread dedicated free must drop its entry via the
    /// slow-route `swap_remove` — the count falling proves the route).
    #[must_use]
    pub fn dedicated_region_count(&self) -> usize {
        self.bookkeeping
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .dedicated
            .len()
    }

    /// Reserved super-pages across all heaps (diagnostics).
    #[must_use]
    pub fn superpage_count(&self) -> usize {
        self.bookkeeping
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .superowners
            .len()
    }
}

impl Registry<MmapBase> {
    /// A registry of `n` mmap-backed heaps (the production shape).
    #[must_use]
    pub fn mmap(n: usize) -> Self {
        Self::with_heaps(|_| MmapBase, n)
    }
}
