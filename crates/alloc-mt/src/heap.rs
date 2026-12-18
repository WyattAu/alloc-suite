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

use core::ptr::{self, NonNull};
use alloc_core::base::{BaseAlloc, MmapBase};
use alloc_st::StAlloc;
use alloc_st::StError as AllocError;

struct HeapSlot<B> {
    engine: UnsafeCell<StAlloc<B>>,
    chain: AtomicUsize,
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

impl<B: BaseAlloc> Registry<B> {
    /// Build a registry with `n` heaps (n ≥ 1, n ≥ live thread count).
    /// `base` builds one base per heap; memory reserves lazily.
    #[must_use]
    pub fn with_heaps(base: impl Fn(usize) -> B, n: usize) -> Self {
        let n = n.max(1);
        let mut heaps = Vec::with_capacity(n);
        for i in 0..n {
            heaps.push(HeapSlot {
                engine: UnsafeCell::new(StAlloc::new(base(i))),
                chain: AtomicUsize::new(usize::MAX),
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
        unsafe { (*slot.engine.get()).alloc(layout) }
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
        let sp_base = alloc_core::superpage::superpage_base(addr);

        // dedicated region (held by the bookkeeping lock): complete the
        // free on the owning engine
        let dedicated_free = {
            let mut bk = self
                .bookkeeping
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            bk.dedicated.iter().position(|(r, _)| r.contains(addr)).and_then(|p| {
                // proven bound: p < dedicated.len()
                #[allow(clippy::indexing_slicing)]
                let (region, owner) = bk.dedicated.swap_remove(p);
                Some((region, owner))
            })
        };
        if let Some((region, owner)) = dedicated_free {
            #[allow(clippy::indexing_slicing)]
            let slot = &self.heaps[owner];
            // SAFETY: region came from this heap's engine.reserve, is
            // live, freed exactly once (removed from bookkeeping above).
            unsafe { (*slot.engine.get()).dealloc(ptr, layout) };
            let _ = region;
            return;
        }

        // super-page block: resolve the owning heap
        let Some((_, owner)) = self.superowners_for(sp_base) else {
            return; // not ours: caller contract violation
        };
        let mine = self.my_heap();
        if owner == mine {
            #[allow(clippy::indexing_slicing)]
            let slot = &self.heaps[mine];
            // SAFETY: live local allocation, matching layout.
            unsafe { (*slot.engine.get()).dealloc(ptr, layout) };
            return;
        }

        // remote: chain-write the block (its first usize bytes are ours
        // while allocated), then CAS it onto the owner's chain head.
        // SAFETY: addr ≥ 8 bytes (smallest class) inside a live
        // super-page of ours; provenance carried by `ptr`.
        unsafe { ptr::write_unaligned(ptr.as_ptr().cast::<usize>(), usize::MAX) };
        #[allow(clippy::indexing_slicing)]
        let slot = &self.heaps[owner];
        let mut head = slot.chain.load(Ordering::Acquire);
        loop {
            // SAFETY: addr is a live block being queued; writing the
            // chain pointer into its first usize bytes is the queue
            // representation (owner frees it after read).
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

    /// Sync this heap's engine inventory (super-page starts, dedicated
    /// regions) into the ownership bookkeeping. Registration is rare
    /// (once per new region); the lock serializes concurrent syncs.
    #[allow(unsafe_code)] // ADR-0011: owner-ordinal engine read
    fn sync(&self, mine: usize) {
        // proven bound: mine < heaps.len()
        #[allow(clippy::indexing_slicing)]
        let slot = &self.heaps[mine];
        // SAFETY: owner-ordinal engine access (single-owner contract).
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
    }

    /// The heap ordinal owning super-page base `sp_base`, if registered.
    /// Returns a copy: the guard must not escape (E0515).
    fn superowners_for(&self, sp_base: usize) -> Option<(usize, usize)> {
        self.bookkeeping
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .superowners
            .iter()
            .find(|(start, _)| *start == sp_base)
            .copied()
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
