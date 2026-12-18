//! # alloc-st
//!
//! Single-threaded allocator core (roadmap S1.09, built under ADR-0000:
//! no performance claims — the G1 gate owns those).
//!
//! Architecture, layered on alloc-core's proven geometry:
//!
//! - **Super-pages** (2 MiB, from any [`BaseAlloc`]) hold 32 spans; span
//!   0 holds all metadata (alloc-core `superpage` module, I3–I6).
//! - **Spans** are class-dedicated: carved per size class, slots carved
//!   by an intrusive free list stored in the free slots themselves
//!   (slot-index chain, `u32`, `END` = empty).
//! - **Class state**: one current span (fast path), an available list
//!   (spans with free slots), a full list (freelist empty). Frees land
//!   in the owning span's freelist — found by masking, no per-allocation
//!   header (the class lives in span meta).
//! - **Large objects** (> 4 KiB or over-aligned) get dedicated regions
//!   straight from the base, tracked exactly.
//! - **Deterministic by construction**: single-threaded LIFO everywhere,
//!   no randomness — the same op sequence on a fresh instance yields
//!   bit-identical addresses (`tests/st_replay.rs` proves it; the `G1`
//!   determinism gate builds on this).
//!
//! `unsafe` is confined to `raw` (ADR-0011 budget) plus scoped allows on
//! the functions that drive it; each block carries its SAFETY argument.

#![no_std]
#![deny(unsafe_code)]

extern crate alloc;

mod meta;
mod raw;

use meta::MetaVec;

#[cfg(kani)]
mod verify;

use core::num::NonZeroUsize;
use core::ptr::{self, NonNull};

use alloc_core::base::{BaseAlloc, BaseError, Region};
use alloc_core::class::{class_for, class_size, CLASS_COUNT};
use alloc_core::superpage::{
    meta_addr, SpanMeta, SpanState, SUPER_BYTES, SPANS_PER_SUPER, SPAN_BYTES,
};

#[cfg(feature = "global")]
pub mod global;
#[cfg(feature = "global")]
pub use global::GlobalStAlloc;

/// End-of-freelist marker (slot-index space).
const END: u32 = u32::MAX;

/// Allocation failure (v0: out of memory only). Kept crate-local instead
/// of `core::alloc::StError` to hold the estate MSRV (1.85; the core
/// type stabilized at 1.100) — the `global` wrapper maps it to null.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StError {
    /// Out of memory (base refused, or heap space exhausted).
    Oom,
}

impl core::fmt::Display for StError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("out of memory")
    }
}

/// Per-class span lists.
#[derive(Debug)]
struct ClassState {
    /// Span currently being popped.
    current: Option<u32>,
    /// Spans with at least one free slot (not current).
    available: MetaVec<u32>,
    /// Spans whose freelist is empty.
    full: MetaVec<u32>,
    /// Cached freelist head of the current span (G1 lever: one chain
    /// read per pop, no meta round-trip). END = stale.
    head_cache: u32,
}

impl ClassState {
    const fn new() -> Self {
        Self {
            current: None,
            available: MetaVec::new(),
            full: MetaVec::new(),
            head_cache: END,
        }
    }
}

/// Global span registry entry.
#[derive(Debug, Clone, Copy)]
struct SpanInfo {
    /// Span base address (inside its super-page, `span_base`-aligned).
    base: usize,
    /// Provenance-carrying span base pointer (miri discipline: derived
    /// from the super-page's `Region::base_ptr()` via `with_addr`).
    base_ptr: *mut u8,
    /// Owning super-page ordinal (index into `superpages`).
    sp: u32,
    /// Span index within the super-page (1..32; 0 is metadata).
    idx: u8,
    /// True for dedicated spans (one block per span, REQ-ST-003).
    dedicated: bool,
}

/// Single-threaded allocator over a [`BaseAlloc`].
///
/// Construct with [`StAlloc::new`]; drive via [`StAlloc::alloc`] /
/// [`StAlloc::dealloc`], or wrap in the `global` feature's
/// `GlobalStAlloc`. Single-threaded by contract: `&mut self` fast paths.
#[derive(Debug)]
pub struct StAlloc<B> {
    /// Owner tag written into every carved span's meta (`reserved[1]`) —
    /// lets a multithreaded front-end route frees without locks.
    owner_tag: core::sync::atomic::AtomicU32,
    base: B,
    /// Reserved super-pages, in reservation order.
    superpages: MetaVec<Region>,
    /// Per super-page: free span indices (`1..SPANS_PER_SUPER`).
    free_spans: MetaVec<u32>,
    /// Global span registry; span id = index here.
    spans: MetaVec<SpanInfo>,
    /// Per-class span lists.
    classes: [ClassState; CLASS_COUNT],
    /// Dedicated large regions (> one span, direct from base).
    dedicated: MetaVec<Region>,
    /// Dedicated span ids (≤ one span, carved from heap space).
    dedicated_spans: MetaVec<u32>,
    /// Invalidated registry ids, recycled on the next carve (ADR-0012
    /// follow-up: the registry is bounded by concurrent spans, not by
    /// carve history).
    dead_sids: MetaVec<u32>,
}

impl<B: BaseAlloc> StAlloc<B> {
    /// Build an allocator over `base`. No memory is reserved until the
    /// first allocation.
    #[must_use]
    pub const fn new(base: B) -> Self {
        Self {
            owner_tag: core::sync::atomic::AtomicU32::new(0),
            base,
            superpages: MetaVec::new(),
            free_spans: MetaVec::new(),
            spans: MetaVec::new(),
            classes: [const { ClassState::new() }; CLASS_COUNT],
            dedicated: MetaVec::new(),
            dedicated_spans: MetaVec::new(),
            dead_sids: MetaVec::new(),
        }
    }

    /// Allocate per `layout`.
    ///
    /// # Errors
    /// [`StError`] when the base cannot supply memory (propagated).
    #[allow(unsafe_code)] // ADR-0011: returns the slot address
    pub fn alloc(&mut self, layout: core::alloc::Layout) -> Result<NonNull<u8>, StError> {
        if layout.size() == 0 {
            // dangling, aligned — std convention for ZSTs (strict
            // provenance: no unsafe needed)
            let dangling = ptr::without_provenance_mut(layout.align());
            // SAFETY: dangling per ZST convention — never dereferenced.
            unsafe {
                return Ok(NonNull::new_unchecked(dangling));
            }
        }
        match class_for(layout.size(), layout.align()) {
            Some(c) => self.alloc_small(c),
            None => self.alloc_dedicated(layout),
        }
    }

    /// Free a previous allocation.
    ///
    /// # Safety
    /// `ptr` must be the address returned by a matching `alloc` (same
    /// layout), not yet freed, from this allocator instance.
    #[allow(unsafe_code)] // ADR-0011: trait-facing contract
    pub unsafe fn dealloc(&mut self, ptr: NonNull<u8>, layout: core::alloc::Layout) {
        if layout.size() == 0 {
            return;
        }
        let addr = ptr.as_ptr().addr();
        let sp_base = alloc_core::superpage::superpage_base(addr);
        if let Some(sp) = self.superpages.iter().position(|r| r.start() == sp_base) {
            let idx = alloc_core::superpage::span_index(addr);
            let Some(sp_region) = self.superpages.get(sp).copied() else {
                return;
            };
            let sp_ptr = sp_region.base_ptr().as_ptr();
            if self.dealloc_dedicated_span(sp, idx, sp_ptr) {
                return;
            }
            self.dealloc_small(addr, layout.size(), layout.align(), sp, idx, sp_ptr);
            return;
        }
        // dedicated region from base
        let pos = self.dedicated.iter().position(|r| r.contains(addr));
        if let Some(region) = pos.and_then(|p| self.dedicated.swap_remove(p)) {
            // SAFETY: region came from self.base.reserve, is live, freed
            // exactly once (removed from the registry above).
            unsafe { self.base.release(region) };
        }
    }

    /// Small path: pop a slot from the current span. The freelist head is
    /// cached in the class state (G1 lever); meta is touched only on
    /// span transitions.
    #[allow(unsafe_code)] // ADR-0011: drives the slot seam
    #[allow(clippy::indexing_slicing)] // c < CLASS_COUNT by class_for (I2)
    fn alloc_small(&mut self, c: usize) -> Result<NonNull<u8>, StError> {
        // ensure a live current span
        if self.classes[c].current.is_none() {
            let (sp, idx) = self.take_free_span()?;
            let sid = self.init_span(sp, idx, c)?;
            self.classes[c].current = Some(sid);
            self.load_head(c, sid);
        }
        loop {
            let head = self.classes[c].head_cache;
            if head != END {
                let Some(sid) = self.classes[c].current else {
                    return Err(StError::Oom);
                };
                let Some(info) = self.spans.get(sid as usize).copied() else {
                    return Err(StError::Oom);
                };
                let cs = class_size(c);
                let slot_addr = info.base + head as usize * cs;
                // SAFETY: slot_addr inside the live span; chain written at
                // carve/push; provenance via base_ptr.
                let next = unsafe {
                    ptr::read_unaligned(info.base_ptr.with_addr(slot_addr).cast::<u32>())
                };
                self.classes[c].head_cache = next;
                #[allow(clippy::cast_possible_truncation)] // head < slots ≤ 16k
                let addr = info.base + head as usize * cs;
                // SAFETY: addr inside the span; provenance via with_addr
                // from the super-page pointer.
                #[allow(unsafe_code)] // ADR-0011: address from own registry
                return Ok(unsafe { NonNull::new_unchecked(info.base_ptr.with_addr(addr)) });
            }
            // cache exhausted: retire the span to the full list, then pick
            // the next span (available or fresh carve) and continue
            if let Some(sid) = self.classes[c].current.take() {
                self.classes[c].full.push(&self.base, sid)?;
            }
            let (sp, idx) = self.take_free_span()?;
            let sid = self.init_span(sp, idx, c)?;
            self.classes[c].current = Some(sid);
            self.load_head(c, sid);
        }
    }

    /// Load the current span's freelist head into the class cache (one
    /// meta read per span transition, not per pop).
    #[allow(unsafe_code)] // ADR-0011: meta head read
    #[allow(clippy::indexing_slicing)] // c < CLASS_COUNT by construction
    fn load_head(&mut self, c: usize, sid: u32) {
        let Some(base_ptr) = self.spans.get(sid as usize).map(|i| i.base_ptr) else {
            self.classes[c].head_cache = END;
            return;
        };
        // SAFETY: head field of a live span (meta_addr contract).
        let head = unsafe { raw::read_free_head(base_ptr) };
        self.classes[c].head_cache = head;
    }


    /// Acquire a free span `(superpage, span index)`, reserving a new
    /// super-page when needed. Free spans are encoded `(sp << 8) | idx`
    /// in one flat LIFO (idx < 32 by I3; sp < 2^24 by reservation count).
    fn take_free_span(&mut self) -> Result<(usize, usize), StError> {
        if let Some(v) = self.free_spans.pop() {
            return Ok(((v >> 8) as usize, (v & 0xFF) as usize));
        }
        let region = reserve_superpage(&self.base)?;
        let ord = self.superpages.len();
        self.superpages.push(&self.base, region)?;
        #[allow(clippy::cast_possible_truncation)] // ord < 2^24 in practice
        let ord32 = ord as u32;
        let mut idx = 1u32;
        while (idx as usize) < SPANS_PER_SUPER {
            self.free_spans.push(&self.base, (ord32 << 8) | idx)?;
            idx += 1;
        }
        let v = self.free_spans.pop().ok_or(StError::Oom)?;
        Ok(((v >> 8) as usize, (v & 0xFF) as usize))
    }

    /// Carve a dedicated span: serves exactly one object, so no freelist
    /// chain is built (a full class-0 chain would be ~8k wasted writes
    /// per span). Meta marks it Active with an empty chain.
    #[allow(unsafe_code)] // ADR-0011: meta write on fresh span
    fn carve_span_dedicated(&mut self) -> Result<u32, StError> {
        let (sp, idx) = self.take_free_span()?;
        // proven bounds: sp < superpages.len(); idx < SPANS_PER_SUPER
        let Some(region) = self.superpages.get(sp).copied() else {
            return Err(StError::Oom);
        };
        let (base, sp_ptr) = (region.start() + idx * SPAN_BYTES, region.base_ptr().as_ptr());
        #[allow(clippy::cast_possible_truncation)] // registry ≤ u32::MAX
        let sid = u32::try_from(self.spans.len()).map_err(|_| StError::Oom)?;
        #[allow(clippy::cast_possible_truncation)] // idx < 32
        let idx8 = idx as u8;
        unsafe {
            raw::write_meta(
                sp_ptr.with_addr(meta_addr(base)),
                SpanMeta {
                    state: SpanState::Active as u32,
                    class_idx: 0,
                    used_slots: 1,
                    free_head: END,
                    // registry id for O(1) free resolution
                    reserved: [sid, 0],
                    epoch: 0,
                },
            );
        }
        let info = SpanInfo {
            base,
            base_ptr: sp_ptr.with_addr(base),
            sp: u32::try_from(sp).map_err(|_| StError::Oom)?,
            idx: idx8,
            dedicated: false,
        };
        if let Some(dead) = self.dead_sids.pop() {
            if let Some(entry) = self.spans.get_mut(dead as usize) {
                *entry = info;
                return Ok(dead);
            }
        }
        self.spans.push(&self.base, info)?;
        Ok(sid)
    }

    /// Turn super-page `sp`'s span `idx` into a live span for class `c`.
    #[allow(unsafe_code)] // ADR-0011: drives the carve/meta seam
    #[allow(clippy::indexing_slicing)] // c < CLASS_COUNT by class_for (I2)
    fn init_span(&mut self, sp: usize, idx: usize, c: usize) -> Result<u32, StError> {
        // proven bounds: sp < superpages.len(); idx < SPANS_PER_SUPER
        let Some(region) = self.superpages.get(sp).copied() else {
            return Err(StError::Oom);
        };
        let (base, sp_ptr) = (region.start() + idx * SPAN_BYTES, region.base_ptr().as_ptr());
        #[allow(clippy::cast_possible_truncation)] // idx < 32
        let idx8 = idx as u8;
        #[allow(clippy::cast_possible_truncation)] // registry ≤ u32::MAX
        let sid = u32::try_from(self.spans.len()).map_err(|_| StError::Oom)?;
        let cs = class_size(c);
        let slots = SPAN_BYTES / cs;
        // proven bound: c < CLASS_COUNT ≤ u32::MAX
        #[allow(clippy::cast_possible_truncation)]
        let c32 = c as u32;
        let owner = self.owner_tag.load(core::sync::atomic::Ordering::Relaxed);
        // SAFETY: base is a freshly carved span (meta written below
        // marks it Active only after the chain is built) — writes land
        // in allocator-owned free slots; provenance via sp_ptr.
        unsafe { raw::carve_span_freelist(sp_ptr.with_addr(base), cs, slots) };
        // SAFETY: meta for span idx lives at super_base + idx*32 (I6) —
        // NOT at the span base (that is slot 0); derived via with_addr
        // from the super-page pointer.
        unsafe {
            raw::write_meta(
                sp_ptr.with_addr(meta_addr(base)),
                SpanMeta {
                    state: SpanState::Active as u32,
                    class_idx: c32,
                    used_slots: 0,
                    free_head: 0,
                    reserved: [sid, owner],
                    epoch: 0,
                },
            );
        }
        let info = SpanInfo {
            base,
            base_ptr: sp_ptr.with_addr(base),
            sp: u32::try_from(sp).map_err(|_| StError::Oom)?,
            idx: idx8,
            dedicated: false,
        };
        if let Some(dead) = self.dead_sids.pop() {
            if let Some(entry) = self.spans.get_mut(dead as usize) {
                *entry = info;
                return Ok(dead);
            }
        }
        self.spans.push(&self.base, info)?;
        Ok(sid)
    }

    /// Dedicated path for large/over-aligned requests. Sizes ≤ one span
    /// carve a dedicated span from heap space (the base may be
    /// single-claim — `StaticBase`); larger goes straight to the base.
    #[allow(unsafe_code)] // ADR-0011: drives the carve/meta seam
    fn alloc_dedicated(&mut self, layout: core::alloc::Layout) -> Result<NonNull<u8>, StError> {
        if layout.size() <= SPAN_BYTES && layout.align() <= SPAN_BYTES {
            let sid = self.carve_span_dedicated()?;
            self.dedicated_spans.push(&self.base, sid)?;
            let Some(span) = self.spans.get(sid as usize).copied() else {
                return Err(StError::Oom);
            };
            // SAFETY: base_ptr is non-null (derived from a live region
            // pointer); provenance carried from the super-page.
            unsafe { return Ok(NonNull::new_unchecked(span.base_ptr)) };
        }
        let align_log2 = layout.align().trailing_zeros();
        let bytes = NonZeroUsize::new(layout.size()).ok_or(StError::Oom)?;
        let region = self.base.reserve(bytes, align_log2).map_err(|e| match e {
            BaseError::OutOfMemory | BaseError::Overflow | BaseError::Unsupported => StError::Oom,
        })?;
        self.dedicated.push(&self.base, region)?;
        Ok(region.base_ptr())
    }

    /// Release a dedicated span containing `addr`; `true` if handled.
    #[allow(unsafe_code)] // ADR-0011: meta reset
    fn dealloc_dedicated_span(&mut self, sp: usize, idx: usize, sp_ptr: *mut u8) -> bool {
        let Some(sid_pos) = self
            .dedicated_spans
            .iter()
            .rposition(|&s| {
                self.spans.get(s as usize).copied().is_some_and(|info| {
                    info.sp as usize == sp && u32::from(info.idx) == u32::try_from(idx).unwrap_or(32)
                })
            })
        else {
            return false;
        };
        let Some(sid) = self.dedicated_spans.swap_remove(sid_pos) else {
            return false;
        };
        let Some(base) = self.spans.get(sid as usize).map(|i| i.base) else {
            return false;
        };
        // SAFETY: ma is the metadata address of a live dedicated span.
        unsafe {
            raw::write_meta(
                sp_ptr.with_addr(meta_addr(base)),
                SpanMeta {
                    state: SpanState::Free as u32,
                    class_idx: 0,
                    used_slots: 0,
                    free_head: END,
                    reserved: [0; 2],
                    epoch: 0,
                },
            );
        }
        // encode (sp << 8) | idx; metadata OOM here only leaks the span
        #[allow(clippy::cast_possible_truncation)] // sp < 2^24, idx < 32
        let _ = self.free_spans.push(&self.base, ((sp as u32) << 8) | idx as u32);
        // invalidate the registry entry (see dealloc_small's return path)
        if let Some(info) = self.spans.as_mut_slice().get_mut(sid as usize) {
            info.sp = u32::MAX;
            info.idx = u8::MAX;
        }
        let _ = self.dead_sids.push(&self.base, sid);
        true
    }

    /// Small free path: land the slot in its owning span's freelist.
    #[allow(unsafe_code)] // ADR-0011: drives the slot/meta seam
    #[allow(clippy::indexing_slicing)] // c < CLASS_COUNT by class_for (I2)
    fn dealloc_small(
        &mut self,
        addr: usize,
        size: usize,
        align: usize,
        sp: usize,
        idx: usize,
        sp_ptr: *mut u8,
    ) {
        let ma = meta_addr(addr);
        let ma_ptr = sp_ptr.with_addr(ma);
        // SAFETY: ma_ptr is the metadata address of a span inside a live
        // super-page of ours (sp matched above); provenance via with_addr
        // from the super-page pointer.
        // span id comes from the meta (written at carve): O(1) resolution
        let (state, c, used, sid) = unsafe { raw::meta_state_class_used(ma_ptr) };
        if c as usize >= CLASS_COUNT || state != SpanState::Active as u32 {
            return;
        }
        let c = c as usize;
        let cs = class_size(c);
        if class_for(size, align) != Some(c) {
            // layout mismatch is a caller contract violation
            return;
        }
        let Some(info) = self.spans.get(sid as usize).copied() else {
            return;
        };
        let (base, base_ptr) = (info.base, info.base_ptr);
        // Diagnostic with full values by design (assert keeps them).
        assert!(
            addr >= base,
            "dealloc_small: addr {addr:#x} below span base {base:#x} (sid {sid}, sp {}, idx {})",
            info.sp,
            info.idx
        );
        let slot = (addr - base) / cs;
        if slot >= SPAN_BYTES / cs {
            return;
        }
        #[allow(clippy::cast_possible_truncation)] // slot < slots/span ≤ 16k
        let slot32 = slot as u32;
        // Cache-coherent push: the current span's head lives in
        // head_cache (single writer: the owner thread); other spans'
        // heads live in their meta.
        let was_full = if self.classes[c].current == Some(sid) {
            let prev = self.classes[c].head_cache;
            // SAFETY: slot inside the live span; provenance via base_ptr.
            unsafe {
                ptr::write_unaligned(
                    base_ptr.with_addr(info.base + slot as usize * cs).cast::<u32>(),
                    prev,
                );
            }
            self.classes[c].head_cache = slot32;
            prev == END
        } else {
            // SAFETY: slot inside the live span; provenance via base_ptr.
            unsafe { raw::push_meta_slot(base_ptr, cs, slot32) }
            false
        };
        if was_full {
            let full = &mut self.classes[c].full;
            if let Some(p) = full.iter().position(|&s| s == sid) {
                // proven bound: p < full.len()
                #[allow(clippy::indexing_slicing)]
                full.swap_remove(p);
            }
            let _ = self.classes[c].available.push(&self.base, sid);
        }
        let _ = used;

        let _ = used;

    }

    /// Free a chain of blocks by address (the remote-free drain path).
    /// The chain is a LIFO stored in each block's first `usize` bytes;
    /// `head == usize::MAX` means empty. Layout is trusted from each
    /// block's span metadata (the span's class is the truth).
    ///
    /// # Safety
    /// Every address on the chain must be a live small-block allocation
    /// from this allocator (queued exactly once, not double-freed).
    #[allow(unsafe_code)] // ADR-0011: drives the meta/slot seam
    #[allow(clippy::indexing_slicing)] // registry/chain indices proven by construction
    #[allow(clippy::cast_possible_truncation)] // slot < slots ≤ 16k; sp/idx fit u32
    pub unsafe fn free_remote_chain(&mut self, head: usize) {
        let mut addr = head;
        while addr != usize::MAX {
            let sp_base = alloc_core::superpage::superpage_base(addr);
            let idx = alloc_core::superpage::span_index(addr);
            let Some(sp_ord) = self.superpages.iter().position(|r| r.start() == sp_base) else {
                break; // not ours: contract violation; stop draining
            };
            let Some(region) = self.superpages.get(sp_ord).copied() else {
                break;
            };
            let sp_ptr = region.base_ptr().as_ptr();
            let ma_ptr = sp_ptr.with_addr(meta_addr(addr));
            // SAFETY: ma_ptr is the metadata address of a span inside our
            // live super-page; provenance via sp_ptr.
            let (state, c, _used, sid) = unsafe { raw::meta_state_class_used(ma_ptr) };
            if state != SpanState::Active as u32 {
                break;
            }
            let Some(info) = self.spans.get_mut(sid as usize) else {
                break;
            };
            // registry/meta cross-check: the entry must be this span
            if info.sp as usize != sp_ord || u32::from(info.idx) != u32::try_from(idx).unwrap_or(32) {
                break;
            }
            let Some(c_idx) = usize::try_from(c).ok().filter(|&v| v < CLASS_COUNT) else {
                break;
            };
            let cs = class_size(c_idx);
            let Some(slot) = addr.checked_sub(info.base).and_then(|off| {
                if off % cs == 0 && off / cs < SPAN_BYTES / cs {
                    Some((off / cs) as u32)
                } else {
                    None
                }
            }) else {
                break;
            };
            let base_ptr = info.base_ptr;
            // SAFETY: validated live span + slot above; provenance via
            // the span's own base_ptr.
            let was_full = unsafe { raw::push_slot(base_ptr, cs, slot) };
            if was_full {
                let full = &mut self.classes[c_idx].full;
                if let Some(p) = full.iter().position(|&s| s == sid) {
                    // proven bound: p < full.len()
                    #[allow(clippy::indexing_slicing)]
                    full.swap_remove(p);
                }
                let _ = self.classes[c_idx].available.push(&self.base, sid);
            }
            // SAFETY: ma_ptr contract as above.
            let now_used = unsafe { raw::used_slots(ma_ptr) };
            if now_used == 0 {
                if self.classes[c_idx].current == Some(sid) {
                    self.classes[c_idx].current = None;
                }
                for list in [&mut self.classes[c_idx].available, &mut self.classes[c_idx].full] {
                    if let Some(p) = list.iter().position(|&s| s == sid) {
                        // proven bound: p < list.len()
                        #[allow(clippy::indexing_slicing)]
                        list.swap_remove(p);
                    }
                }
                // SAFETY: resetting a fully-freed span's meta to Free.
                unsafe {
                    raw::write_meta(
                        ma_ptr,
                        SpanMeta {
                            state: SpanState::Free as u32,
                            class_idx: 0,
                            used_slots: 0,
                            free_head: END,
                            reserved: [0; 2],
                            epoch: 0,
                        },
                    );
                }
                // proven bound: sp_ord < free_spans.len()
                #[allow(clippy::indexing_slicing)]
                // encode (sp << 8) | idx; metadata OOM here only leaks
                // the span (its slots are simply never reused)
                #[allow(clippy::cast_possible_truncation)] // sp < 2^24, idx < 32
                let _ = self
                    .free_spans
                    .push(&self.base, ((sp_ord as u32) << 8) | idx as u32);
                // invalidate the registry entry (re-carve pushes a new id)
                info.sp = u32::MAX;
                info.idx = u8::MAX;
            }
            // SAFETY: addr is a live block of this span; its first usize
            // bytes hold the next chain address.
            addr = unsafe { ptr::read_unaligned(base_ptr.with_addr(addr).cast::<usize>()) };
        }
    }

    /// Set the owner tag stamped into every subsequently carved span's
    /// meta (`reserved[1]`) — the multithreaded front-end's lock-free
    /// free-routing key.
    pub fn set_owner_tag(&self, tag: u32) {
        self.owner_tag.store(tag, core::sync::atomic::Ordering::Relaxed);
    }

    /// Reserved super-pages (diagnostics).
    #[must_use]
    pub fn superpage_count(&self) -> usize {
        self.superpages.len()
    }

    /// Starts of all reserved super-pages (registration surface for the
    /// multithreaded front-end: alloc-mt syncs these into its ownership
    /// bookkeeping so foreign frees resolve).
    pub fn superpage_starts(&self) -> alloc::vec::Vec<usize> {
        self.superpages.iter().map(alloc_core::base::Region::start).collect()
    }

    /// Handles of dedicated regions (> one span, direct from base), for
    /// ownership registration by the multithreaded front-end.
    pub fn dedicated_regions(&self) -> alloc::vec::Vec<alloc_core::base::Region> {
        self.dedicated.iter().copied().collect()
    }

    /// Registry entries (diagnostics: grows on every re-carve).
    #[must_use]
    pub fn span_count(&self) -> usize {
        self.spans.len()
    }
}

/// Reserve a fresh 2 MiB-aligned super-page and initialize its metadata
/// span (all spans Free).
#[allow(unsafe_code)] // ADR-0011: drives the meta seam on fresh memory
fn reserve_superpage<B: BaseAlloc>(base: &B) -> Result<Region, StError> {
    let region = base
        .reserve(
            NonZeroUsize::new(SUPER_BYTES).ok_or(StError::Oom)?,
            21,
        )
        .map_err(|_| StError::Oom)?;
    if region.start() % SUPER_BYTES != 0 || region.bytes() < SUPER_BYTES {
        // base could not honor the geometry contract
        // SAFETY: region is live from reserve; releasing immediately.
        unsafe { base.release(region) };
        return Err(StError::Oom);
    }
    // SAFETY: the metadata span lies inside the freshly reserved
    // (zeroed, I10) super-page; writes stay within META_BYTES (I6);
    // provenance via with_addr from the region's own pointer.
    let map_ptr = region.base_ptr().as_ptr();
    for idx in 0..SPANS_PER_SUPER {
        let ma = region.start() + alloc_core::superpage::meta_offset(idx);
        unsafe {
            raw::write_meta(
                map_ptr.with_addr(ma),
                SpanMeta {
                    state: SpanState::Free as u32,
                    class_idx: 0,
                    used_slots: 0,
                    free_head: END,
                    reserved: [0; 2],
                    epoch: 0,
                },
            );
        }
    }
    Ok(region)
}


