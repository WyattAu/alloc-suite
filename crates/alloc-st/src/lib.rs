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

mod raw;

#[cfg(kani)]
mod verify;

use alloc::vec::Vec;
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
#[derive(Debug, Default)]
struct ClassState {
    /// Span currently being popped.
    current: Option<u32>,
    /// Spans with at least one free slot (not current).
    available: Vec<u32>,
    /// Spans whose freelist is empty.
    full: Vec<u32>,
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
}

/// Single-threaded allocator over a [`BaseAlloc`].
///
/// Construct with [`StAlloc::new`]; drive via [`StAlloc::alloc`] /
/// [`StAlloc::dealloc`], or wrap in the `global` feature's
/// `GlobalStAlloc`. Single-threaded by contract: `&mut self` fast paths.
#[derive(Debug)]
pub struct StAlloc<B> {
    base: B,
    /// Reserved super-pages, in reservation order.
    superpages: Vec<Region>,
    /// Per super-page: free span indices (`1..SPANS_PER_SUPER`).
    free_spans: Vec<Vec<usize>>,
    /// Global span registry; span id = index here.
    spans: Vec<SpanInfo>,
    /// Per-class span lists.
    classes: [ClassState; CLASS_COUNT],
    /// Dedicated large regions (> one span, direct from base).
    dedicated: Vec<Region>,
    /// Dedicated span ids (≤ one span, carved from heap space).
    dedicated_spans: Vec<u32>,
}

impl<B: BaseAlloc> StAlloc<B> {
    /// Build an allocator over `base`. No memory is reserved until the
    /// first allocation.
    #[must_use]
    pub const fn new(base: B) -> Self {
        Self {
            base,
            superpages: Vec::new(),
            free_spans: Vec::new(),
            spans: Vec::new(),
            classes: [const {
                ClassState {
                    current: None,
                    available: Vec::new(),
                    full: Vec::new(),
                }
            }; CLASS_COUNT],
            dedicated: Vec::new(),
            dedicated_spans: Vec::new(),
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
            // proven bound: sp < superpages.len()
            #[allow(clippy::indexing_slicing)]
            let sp_ptr = self.superpages[sp].base_ptr().as_ptr();
            if self.dealloc_dedicated_span(sp, idx, sp_ptr) {
                return;
            }
            self.dealloc_small(addr, layout.size(), layout.align(), sp, idx, sp_ptr);
            return;
        }
        // dedicated region from base
        let pos = self.dedicated.iter().position(|r| r.contains(addr));
        if let Some(p) = pos {
            // proven bound: p < dedicated.len()
            #[allow(clippy::indexing_slicing)]
            let region = self.dedicated[p];
            // SAFETY: region came from self.base.reserve, is live, freed
            // exactly once (removed below).
            unsafe { self.base.release(region) };
            self.dedicated.swap_remove(p);
        }
    }

    /// Small path: pop a slot from the current span.
    #[allow(unsafe_code)] // ADR-0011: drives the slot seam
    #[allow(clippy::indexing_slicing)] // c < CLASS_COUNT by class_for (I2)
    fn alloc_small(&mut self, c: usize) -> Result<NonNull<u8>, StError> {
        if self.classes[c].current.is_none() {
            let sid = match self.classes[c].available.pop() {
                Some(id) => id,
                None => self.carve_span(c)?,
            };
            self.classes[c].current = Some(sid);
        }
        let Some(sid) = self.classes[c].current else {
            return Err(StError::Oom);
        };
        let cs = class_size(c);
        // proven bound: sid < spans.len() (ids are registry indices)
        #[allow(clippy::indexing_slicing)]
        let (base, base_ptr) = {
            let info = &self.spans[sid as usize];
            (info.base, info.base_ptr)
        };
        // SAFETY: base is a live span owned by self (current list), cs is
        // its class size — pop_slot's contract holds; provenance carried
        // by base_ptr (derived from the super-page Region).
        let (slot, exhausted) = unsafe { raw::pop_slot(base_ptr, cs) };
        if exhausted {
            // freelist empty after this pop: current span is full
            self.classes[c].current = None;
            self.classes[c].full.push(sid);
        }
        #[allow(clippy::cast_possible_truncation)] // slot < slots/span ≤ 16k
        let addr = base + slot as usize * cs;
        // SAFETY: addr inside the span; provenance via with_addr from the
        // super-page pointer.
        unsafe { Ok(NonNull::new_unchecked(base_ptr.with_addr(addr))) }
    }

    /// Carve a fresh span for class `c` from a super-page (new one if
    /// needed). Returns the new span id.
    #[allow(unsafe_code)] // ADR-0011: drives the meta/carve seam
    fn carve_span(&mut self, c: usize) -> Result<u32, StError> {
        let (sp, idx) = self.take_free_span()?;
        self.init_span(sp, idx, c)
    }

    /// Acquire a free span `(superpage, span index)`, reserving a new
    /// super-page when needed.
    fn take_free_span(&mut self) -> Result<(usize, usize), StError> {
        let mut found: Option<(usize, usize)> = None;
        for (ord, list) in self.free_spans.iter_mut().enumerate().rev() {
            if let Some(idx) = list.pop() {
                found = Some((ord, idx));
                break;
            }
        }
        if let Some(x) = found {
            return Ok(x);
        }
        let region = reserve_superpage(&self.base)?;
        let ord = self.superpages.len();
        self.superpages.push(region);
        // reversed so pop() yields span 1 first (0 is metadata)
        self.free_spans.push((1..SPANS_PER_SUPER).rev().collect());
        // proven bound: just pushed
        #[allow(clippy::indexing_slicing)]
        let idx = self.free_spans[ord].pop().ok_or(StError::Oom)?;
        Ok((ord, idx))
    }

    /// Carve a dedicated span: serves exactly one object, so no freelist
    /// chain is built (a full class-0 chain would be ~8k wasted writes
    /// per span). Meta marks it Active with an empty chain.
    #[allow(unsafe_code)] // ADR-0011: meta write on fresh span
    fn carve_span_dedicated(&mut self) -> Result<u32, StError> {
        let (sp, idx) = self.take_free_span()?;
        // proven bounds: sp < superpages.len(); idx < SPANS_PER_SUPER
        #[allow(clippy::indexing_slicing)]
        let (base, sp_ptr) = {
            let region = &self.superpages[sp];
            (region.start() + idx * SPAN_BYTES, region.base_ptr().as_ptr())
        };
        #[allow(clippy::cast_possible_truncation)] // registry ≤ u32::MAX
        let sid = u32::try_from(self.spans.len()).map_err(|_| StError::Oom)?;
        #[allow(clippy::cast_possible_truncation)] // idx < 32
        let idx8 = idx as u8;
        // SAFETY: meta address inside a live super-page; no chain build.
        unsafe {
            raw::write_meta(
                sp_ptr.with_addr(meta_addr(base)),
                SpanMeta {
                    state: SpanState::Active as u32,
                    class_idx: 0,
                    used_slots: 1,
                    free_head: END,
                    reserved: [0; 2],
                    epoch: 0,
                },
            );
        }
        self.spans.push(SpanInfo {
            base,
            base_ptr: sp_ptr.with_addr(base),
            sp: u32::try_from(sp).map_err(|_| StError::Oom)?,
            idx: idx8,
        });
        Ok(sid)
    }

    /// Turn super-page `sp`'s span `idx` into a live span for class `c`.
    #[allow(unsafe_code)] // ADR-0011: drives the carve/meta seam
    #[allow(clippy::indexing_slicing)] // c < CLASS_COUNT by class_for (I2)
    fn init_span(&mut self, sp: usize, idx: usize, c: usize) -> Result<u32, StError> {
        // proven bounds: sp < superpages.len(); idx < SPANS_PER_SUPER
        #[allow(clippy::indexing_slicing)]
        let (base, sp_ptr) = {
            let region = &self.superpages[sp];
            (region.start() + idx * SPAN_BYTES, region.base_ptr().as_ptr())
        };
        #[allow(clippy::cast_possible_truncation)] // idx < 32
        let idx8 = idx as u8;
        #[allow(clippy::cast_possible_truncation)] // registry ≤ u32::MAX
        let sid = u32::try_from(self.spans.len()).map_err(|_| StError::Oom)?;
        let cs = class_size(c);
        let slots = SPAN_BYTES / cs;
        // proven bound: c < CLASS_COUNT ≤ u32::MAX
        #[allow(clippy::cast_possible_truncation)]
        let c32 = c as u32;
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
                    reserved: [0; 2],
                    epoch: 0,
                },
            );
        }
        self.spans.push(SpanInfo {
            base,
            base_ptr: sp_ptr.with_addr(base),
            sp: u32::try_from(sp).map_err(|_| StError::Oom)?,
            idx: idx8,
        });
        Ok(sid)
    }

    /// Dedicated path for large/over-aligned requests. Sizes ≤ one span
    /// carve a dedicated span from heap space (the base may be
    /// single-claim — `StaticBase`); larger goes straight to the base.
    #[allow(unsafe_code)] // ADR-0011: drives the carve/meta seam
    fn alloc_dedicated(&mut self, layout: core::alloc::Layout) -> Result<NonNull<u8>, StError> {
        if layout.size() <= SPAN_BYTES && layout.align() <= SPAN_BYTES {
            let sid = self.carve_span_dedicated()?;
            self.dedicated_spans.push(sid);
            // proven bound: sid < spans.len()
            #[allow(clippy::indexing_slicing)]
            let span = self.spans[sid as usize];
            // SAFETY: base_ptr is non-null (derived from a live region
            // pointer); provenance carried from the super-page.
            unsafe { return Ok(NonNull::new_unchecked(span.base_ptr)) };
        }
        let align_log2 = layout.align().trailing_zeros();
        let bytes = NonZeroUsize::new(layout.size()).ok_or(StError::Oom)?;
        let region = self.base.reserve(bytes, align_log2).map_err(|e| match e {
            BaseError::OutOfMemory | BaseError::Overflow | BaseError::Unsupported => StError::Oom,
        })?;
        self.dedicated.push(region);
        Ok(region.base_ptr())
    }

    /// Release a dedicated span containing `addr`; `true` if handled.
    #[allow(unsafe_code)] // ADR-0011: meta reset
    fn dealloc_dedicated_span(&mut self, sp: usize, idx: usize, sp_ptr: *mut u8) -> bool {
        let Some(sid_pos) = self
            .dedicated_spans
            .iter()
            .rposition(|&s| {
                // proven bound: s < spans.len() (ids are registry indices)
                #[allow(clippy::indexing_slicing)]
                let info = self.spans[s as usize];
                info.sp as usize == sp && u32::from(info.idx) == u32::try_from(idx).unwrap_or(32)
            })
        else {
            return false;
        };
        // proven bound: sid_pos < dedicated_spans.len()
        #[allow(clippy::indexing_slicing)]
        let sid = self.dedicated_spans[sid_pos];
        self.dedicated_spans.swap_remove(sid_pos);
        // proven bound: sid < spans.len()
        #[allow(clippy::indexing_slicing)]
        let base = self.spans[sid as usize].base;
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
        // proven bound: sp < free_spans.len()
        #[allow(clippy::indexing_slicing)]
        self.free_spans[sp].push(idx);
        // invalidate the registry entry (see dealloc_small's return path)
        #[allow(clippy::indexing_slicing)] // sid < spans.len()
        {
            let info = &mut self.spans[sid as usize];
            info.sp = u32::MAX;
            info.idx = u8::MAX;
        }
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
        let (state, c, used) = unsafe { raw::meta_state_class_used(ma_ptr) };
        if c as usize >= CLASS_COUNT || state != SpanState::Active as u32 {
            return;
        }
        let c = c as usize;
        let cs = class_size(c);
        if class_for(size, align) != Some(c) {
            // layout mismatch is a caller contract violation
            return;
        }
        let Some(sid_pos) = self
            .spans
            .iter()
            .rposition(|s| s.sp as usize == sp && u32::from(s.idx) == u32::try_from(idx).unwrap_or(32))
        else {
            return;
        };
        #[allow(clippy::cast_possible_truncation)] // registry ≤ u32::MAX
        let Ok(sid) = u32::try_from(sid_pos) else {
            return;
        };
        // proven bound: sid < spans.len()
        #[allow(clippy::indexing_slicing)]
        let (base, base_ptr) = {
            let info = &self.spans[sid as usize];
            (info.base, info.base_ptr)
        };
        let slot = (addr - base) / cs;
        if slot >= SPAN_BYTES / cs {
            return;
        }
        #[allow(clippy::cast_possible_truncation)] // slot < slots/span ≤ 16k
        let slot32 = slot as u32;
        // SAFETY: base is the live span owning addr (matched via meta +
        // registry); slot is inside it by the bound above; provenance
        // carried by base_ptr.
        let was_full = unsafe { raw::push_slot(base_ptr, cs, slot32) };
        if was_full {
            let full = &mut self.classes[c].full;
            if let Some(p) = full.iter().position(|&s| s == sid) {
                // proven bound: p < full.len()
                #[allow(clippy::indexing_slicing)]
                full.swap_remove(p);
            }
            self.classes[c].available.push(sid);
        }
        // span fully free → return it to the super-page
        // SAFETY: ma_ptr contract as above.
        let now_used = unsafe { raw::used_slots(ma_ptr) };
        if now_used == 0 {
            if self.classes[c].current == Some(sid) {
                self.classes[c].current = None;
            }
            for list in [&mut self.classes[c].available, &mut self.classes[c].full] {
                if let Some(p) = list.iter().position(|&s| s == sid) {
                    // proven bound: p < list.len()
                    #[allow(clippy::indexing_slicing)]
                    list.swap_remove(p);
                }
            }
            // SAFETY: resetting a fully-freed span's meta to Free;
            // provenance via with_addr from the super-page pointer.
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
            // proven bound: sp < free_spans.len()
            #[allow(clippy::indexing_slicing)]
            self.free_spans[sp].push(idx);
        }
        let _ = used;
    }

    /// Reserved super-pages (diagnostics).
    #[must_use]
    pub fn superpage_count(&self) -> usize {
        self.superpages.len()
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


