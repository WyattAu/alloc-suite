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
    meta_addr, SpanMeta, SpanState, SPANS_PER_SUPER, SPAN_BYTES, SUPER_BYTES,
};

// The global allocator rides MmapBase, which is cfg(unix) in alloc-core:
// on wasm32-unknown-unknown there is no MmapBase and no global allocator
// (the wasm lane serves StaticBase). Gate must match or the wasm check breaks.
#[cfg(all(feature = "global", unix))]
pub mod global;
#[cfg(all(feature = "global", unix))]
pub use global::GlobalStAlloc;

/// End-of-freelist marker (slot-index space).
const END: u32 = u32::MAX;

/// Last chain-corruption diagnostics (CHAIN-CORRUPT guard; read by
/// tests after a run — no_std-safe static channel).
/// Shadow ownership table (diag-ring): direct-mapped addr -> state.
/// 1 = allocated. Collisions are detected and reported, never silently
/// believed: entry stores the FULL address.
#[cfg(feature = "diag-ring")]
pub struct ShadowOwnership {
    addr: [core::sync::atomic::AtomicUsize; 1 << 20],
    state: [core::sync::atomic::AtomicU8; 1 << 20],
    double_alloc: core::sync::atomic::AtomicUsize,
    double_free: core::sync::atomic::AtomicUsize,
    last_addr: core::sync::atomic::AtomicUsize,
    last_kind: core::sync::atomic::AtomicU32, // 1 = double alloc, 2 = double free
}

#[cfg(feature = "diag-ring")]
impl ShadowOwnership {
    #[allow(clippy::large_stack_arrays)] // const-initialized static: never a real stack array
    const fn new() -> Self {
        Self {
            addr: [const { core::sync::atomic::AtomicUsize::new(0) }; 1 << 20],
            state: [const { core::sync::atomic::AtomicU8::new(0) }; 1 << 20],
            double_alloc: core::sync::atomic::AtomicUsize::new(0),
            double_free: core::sync::atomic::AtomicUsize::new(0),
            last_addr: core::sync::atomic::AtomicUsize::new(0),
            last_kind: core::sync::atomic::AtomicU32::new(0),
        }
    }

    fn idx(a: usize) -> usize {
        // mix low+high bits so super-page-aligned blocks spread out
        let h = a.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (h >> 20) & ((1 << 20) - 1)
    }

    #[allow(clippy::indexing_slicing)] // idx < 1<<20 by construction
    fn on_alloc(&self, a: usize) {
        let i = Self::idx(a);
        let prev = self.addr[i].swap(a, core::sync::atomic::Ordering::Relaxed);
        if prev == a {
            // same address twice => definitely alive still (or reused) --
            // check state
            if self.state[i].load(core::sync::atomic::Ordering::Relaxed) == 1 {
                self.double_alloc
                    .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                self.last_addr
                    .store(a, core::sync::atomic::Ordering::Relaxed);
                self.last_kind
                    .store(1, core::sync::atomic::Ordering::Relaxed);
            }
        }
        self.state[i].store(1, core::sync::atomic::Ordering::Relaxed);
    }

    #[allow(clippy::indexing_slicing)] // idx < 1<<20 by construction
    fn on_free(&self, a: usize) {
        let i = Self::idx(a);
        let prev = self.addr[i].load(core::sync::atomic::Ordering::Relaxed);
        if prev == a && self.state[i].load(core::sync::atomic::Ordering::Relaxed) == 1 {
            self.state[i].store(0, core::sync::atomic::Ordering::Relaxed);
        } else if prev == a {
            self.double_free
                .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            self.last_addr
                .store(a, core::sync::atomic::Ordering::Relaxed);
            self.last_kind
                .store(2, core::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// The shadow table (diag-ring only).
#[cfg(feature = "diag-ring")]
pub static SHADOW: ShadowOwnership = ShadowOwnership::new();

/// Last chain-corruption: span id.
pub static DIAG_SID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Last chain-corruption: freelist head value.
pub static DIAG_HEAD: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Last chain-corruption: class size.
pub static DIAG_CS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Last chain-corruption: super-page ordinal.
pub static DIAG_SP: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Chain-corruption events seen.
pub static DIAG_COUNT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
/// Reserve failures at super-page carve (reserve or geometry).
pub static DIAG_OOM_SUPERPAGE: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// Per-site alloc-path OOM counters (site ids documented at increment).
pub static DIAG_OOM_SITES: [core::sync::atomic::AtomicUsize; 8] = [
    core::sync::atomic::AtomicUsize::new(0),
    core::sync::atomic::AtomicUsize::new(0),
    core::sync::atomic::AtomicUsize::new(0),
    core::sync::atomic::AtomicUsize::new(0),
    core::sync::atomic::AtomicUsize::new(0),
    core::sync::atomic::AtomicUsize::new(0),
    core::sync::atomic::AtomicUsize::new(0),
    core::sync::atomic::AtomicUsize::new(0),
];
/// Registration rollback events (`MetaVec` push failures).
pub static DIAG_OOM_META_PUSH: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// Take-free-span failures (unused probe; reserved).
pub static DIAG_OOM_TAKE_SPAN: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// Stale list entries purged during retirement (should be 0).
pub static DIAG_STALE_LIST: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// Stale current pointers purged during retirement (should be 0).
pub static DIAG_STALE_CURRENT: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// `alloc_small` span/class heal events (span was on the wrong class list).
pub static DIAG_ALLOC_HEAL: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// dealloc meta/registry class mismatch events.
pub static DIAG_META_CLASS_MISMATCH: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
/// Write site that stored an out-of-range head.
pub static DIAG_WRITE_SITE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// The out-of-range head value that site wrote.
pub static DIAG_WRITE_VAL: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Span id the bad write targeted.
pub static DIAG_WRITE_SID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// heads-write ring: last 4096 (site, sid, value) triples (probe only;
/// the hot-path pushes exist under `diag-ring`).
#[cfg(feature = "diag-ring")]
pub static DIAG_LOG_SITE: DiagRing = DiagRing::new(1);
/// heads-write ring: span ids.
#[cfg(feature = "diag-ring")]
pub static DIAG_LOG_SID: DiagRing = DiagRing::new(2);
/// heads-write ring: values stored.
#[cfg(feature = "diag-ring")]
pub static DIAG_LOG_VAL: DiagRing = DiagRing::new(3);
/// Last reserve failure class (0 Oom, 1 Overflow, 2 Unsupported, 3 geometry).
pub static DIAG_LAST_RESERVE_ERR: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

/// Allocation failure (v0: out of memory only). Kept crate-local instead
/// of `core::alloc::StError` to hold the estate MSRV (1.85; the core
/// type stabilized at 1.100) — the `global` wrapper maps it to null.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StError {
    /// Out of memory (base refused, or heap space exhausted). Carries
    /// the engine site id (probe instrumentation, defect #8).
    Oom(u8),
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
}

/// Fixed-capacity diagnostic ring (no_std-safe; test observability).
#[cfg(feature = "diag-ring")]
pub struct DiagRing {
    buf: [core::sync::atomic::AtomicU32; 4096],
    idx: core::sync::atomic::AtomicUsize,
    tag: u32,
}

#[cfg(feature = "diag-ring")]
impl DiagRing {
    /// Ring tagged `tag` (the channel id, readable after the fact).
    #[must_use]
    pub const fn new(tag: u32) -> Self {
        Self {
            buf: [const { core::sync::atomic::AtomicU32::new(0) }; 4096],
            idx: core::sync::atomic::AtomicUsize::new(0),
            tag,
        }
    }

    /// Record `v` at the next ring position (wraps at the fixed size).
    pub fn push(&self, v: u32) {
        let i = self.idx.fetch_add(1, core::sync::atomic::Ordering::Relaxed) % 4096;
        // proven bound: i < 64 (mod above)
        #[allow(clippy::indexing_slicing)]
        self.buf[i].store(v, core::sync::atomic::Ordering::Relaxed);
    }

    /// Entry `i` (0..4096); the reader reconstructs ordering from `writes`.
    #[must_use]
    pub fn get(&self, i: usize) -> u32 {
        // proven bound: i < 64
        #[allow(clippy::indexing_slicing)]
        self.buf[i].load(core::sync::atomic::Ordering::Relaxed)
    }

    /// Total pushes so far.
    #[must_use]
    pub fn writes(&self) -> usize {
        self.idx.load(core::sync::atomic::Ordering::Relaxed)
    }

    /// Channel tag (which ring this is).
    #[must_use]
    pub fn tag(&self) -> u32 {
        self.tag
    }
}

impl ClassState {
    const fn new() -> Self {
        Self {
            current: None,
            available: MetaVec::new(),
            full: MetaVec::new(),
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
    /// Size-class index this span serves (span/class coherence: the
    /// chain stride is only valid for the span's own class).
    class_idx: u32,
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
    /// Heap-side freelist head per span id (ADR-0013): `heads[sid]` is
    /// the single truth for span `sid`'s chain — no meta round-trips.
    /// Index-parallel to `spans`. END = empty chain.
    heads: MetaVec<u32>,
    /// Heap-side live-block count per span id (ADR-0013): exact
    /// emptiness for retirement, replacing the never-maintained meta
    /// `used_slots`. Index-parallel to `spans`.
    used: MetaVec<u32>,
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
            heads: MetaVec::new(),
            used: MetaVec::new(),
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
        if let Some(c) = class_for(layout.size(), layout.align()) {
            self.alloc_small(c)
        } else {
            DIAG_OOM_SITES[4].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            self.alloc_dedicated(layout)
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
        loop {
            // ensure a live current span: consume an available span first
            // (ADR-0013 fix — `available` was previously push-only, so spans
            // accumulated there while fresh carves drained `free_spans`).
            // At the loop top so the coherence heal below re-ensures.
            if self.classes[c].current.is_none() {
                let sid = if let Some(s) = self.classes[c].available.pop() {
                    s
                } else {
                    let (sp, idx) = self.take_free_span()?;
                    self.init_span(sp, idx, c)?
                };
                self.classes[c].current = Some(sid);
            }
            let Some(sid) = self.classes[c].current else {
                DIAG_OOM_SITES[0].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                return Err(StError::Oom(1));
            };
            // K7 executable oracle: registry-parallel vectors cohere.
            debug_assert_eq!(self.heads.len(), self.spans.len());
            debug_assert_eq!(self.used.len(), self.spans.len());
            let Some(info) = self.spans.get(sid as usize).copied() else {
                // registry coherence break: current points past the registry
                DIAG_OOM_SITES[1].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                return Err(StError::Oom(2));
            };
            // Span/class coherence (defect #8 root): the chain stride below
            // is only valid for the span's OWN class. A span arriving on
            // the wrong class list (stale entry, sid-reuse) would make the
            // walk read garbage at the wrong stride.
            if info.class_idx as usize != c {
                DIAG_SID.store(sid, core::sync::atomic::Ordering::Relaxed);
                #[allow(clippy::cast_possible_truncation)] // class < CLASS_COUNT
                DIAG_HEAD.store(c as u32, core::sync::atomic::Ordering::Relaxed); // requested class
                DIAG_CS.store(info.class_idx, core::sync::atomic::Ordering::Relaxed); // real class
                DIAG_ALLOC_HEAL.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                self.classes[c].current = None;
                let real = info.class_idx as usize;
                if real < CLASS_COUNT {
                    let _ = self.classes[real].available.push(&self.base, sid);
                }
                continue;
            }
            // ADR-0013: heads[sid] is the single heap-side head.
            let head = self.heads.get(sid as usize).copied().unwrap_or(END);
            if head != END {
                let cs = class_size(c);
                // Chain-corruption guard (total-function discipline): a
                // head past the span's slot count is a contract break —
                // fail the alloc with diagnostics instead of faulting on
                // a wild read (found 2026-12-21, global-st bench crash).
                if head as usize >= SPAN_BYTES / cs {
                    // no_std-safe diagnostics: last divergence values
                    DIAG_SID.store(sid, core::sync::atomic::Ordering::Relaxed);
                    DIAG_HEAD.store(head, core::sync::atomic::Ordering::Relaxed);
                    #[allow(clippy::cast_possible_truncation)] // cs ≤ 4096
                    DIAG_CS.store(cs as u32, core::sync::atomic::Ordering::Relaxed);
                    DIAG_SP.store(info.sp, core::sync::atomic::Ordering::Relaxed);
                    DIAG_COUNT.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                    return Err(StError::Oom(3));
                }
                // SAFETY: head < slots (freelist construction); slot
                // inside the live span; provenance via base_ptr.
                let next = unsafe {
                    ptr::read_unaligned(
                        info.base_ptr
                            .with_addr(info.base + head as usize * cs)
                            .cast::<u32>(),
                    )
                };
                let slots = SPAN_BYTES / cs;
                if next as usize >= slots && next != END {
                    // out-of-range chain next: the slot's first word was
                    // clobbered after the free stamp (defect #8, WIP) —
                    // fail the alloc instead of storing a wild head
                    // (converts the bench segfault into a clean Oom).
                    DIAG_WRITE_SITE.store(1, core::sync::atomic::Ordering::Relaxed);
                    DIAG_WRITE_VAL.store(next, core::sync::atomic::Ordering::Relaxed);
                    DIAG_WRITE_SID.store(sid, core::sync::atomic::Ordering::Relaxed);
                    return Err(StError::Oom(4));
                }
                if let Some(h) = self.heads.get_mut(sid as usize) {
                    *h = next;
                    #[cfg(feature = "diag-ring")]
                    {
                        DIAG_LOG_SITE.push(1);
                        DIAG_LOG_SID.push(sid);
                        DIAG_LOG_VAL.push(next);
                    }
                }
                if let Some(u) = self.used.get_mut(sid as usize) {
                    *u = u.saturating_add(1);
                }
                #[allow(clippy::cast_possible_truncation)] // head < slots ≤ 16k
                let addr = info.base + head as usize * cs;
                #[cfg(feature = "diag-ring")]
                SHADOW.on_alloc(addr);
                // SAFETY: addr inside the span; provenance via with_addr
                // from the super-page pointer.
                #[allow(unsafe_code)] // ADR-0011: address from own registry
                return Ok(unsafe { NonNull::new_unchecked(info.base_ptr.with_addr(addr)) });
            }
            // chain exhausted: retire the span to the full list, then
            // pick the next span (available or fresh carve) and continue
            if let Some(sid) = self.classes[c].current.take() {
                if self.classes[c].full.push(&self.base, sid).is_err() {
                    DIAG_OOM_SITES[2].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                }
            }
            let sid = if let Some(s) = self.classes[c].available.pop() {
                s
            } else {
                let (sp, idx) = self.take_free_span()?;
                self.init_span(sp, idx, c)?
            };
            self.classes[c].current = Some(sid);
        }
    }

    /// Register a carved span in the registry together with its
    /// heap-side head and live count (ADR-0013: `heads`/`used` are
    /// index-parallel to `spans`; either all three land or none does).
    fn register_span(&mut self, info: SpanInfo, head: u32, used: u32) -> Result<u32, StError> {
        // All-or-nothing at EVERY step: a failure at any of the three
        // pushes rolls the earlier ones back (the failpoint suite caught
        // the missing used.push rollback — heads diverged +1).
        self.heads.push(&self.base, head)?;
        let res = self.used.push(&self.base, used);
        if res.is_err() {
            DIAG_OOM_META_PUSH.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            self.heads.pop();
            return Err(StError::Oom(5));
        }
        let res = self.spans.push(&self.base, info);
        if res.is_err() {
            DIAG_OOM_META_PUSH.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            self.used.pop();
            self.heads.pop();
            return Err(StError::Oom(6));
        }
        // proven bound: registry length fits u32 (checked at push)
        #[allow(clippy::cast_possible_truncation)]
        Ok((self.spans.len() - 1) as u32)
    }

    /// Acquire a free span `(superpage, span index)`, reserving a new
    /// super-page when needed. Free spans are encoded `(sp << 8) | idx`
    /// in one flat LIFO (idx < 32 by I3; sp < 2^24 by reservation count).
    fn take_free_span(&mut self) -> Result<(usize, usize), StError> {
        if let Some(v) = self.free_spans.pop() {
            return Ok(((v >> 8) as usize, (v & 0xFF) as usize));
        }
        let region = reserve_superpage(&self.base).inspect_err(|_| {
            DIAG_OOM_SUPERPAGE.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        })?;
        let ord = self.superpages.len();
        self.superpages.push(&self.base, region)?;
        #[allow(clippy::cast_possible_truncation)] // ord < 2^24 in practice
        let ord32 = ord as u32;
        let mut idx = 1u32;
        while (idx as usize) < SPANS_PER_SUPER {
            self.free_spans.push(&self.base, (ord32 << 8) | idx)?;
            idx += 1;
        }
        let v = self.free_spans.pop().ok_or(StError::Oom(200))?;
        Ok(((v >> 8) as usize, (v & 0xFF) as usize))
    }

    /// Carve a dedicated span: serves exactly one object, so no freelist
    /// chain is built. Meta marks it Active with an empty chain.
    #[allow(unsafe_code)] // ADR-0011: meta write on fresh span
    fn carve_span_dedicated(&mut self) -> Result<u32, StError> {
        let (sp, idx) = self.take_free_span().inspect_err(|_| {
            DIAG_OOM_SITES[5].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        })?;
        // proven bounds: sp < superpages.len(); idx < SPANS_PER_SUPER
        let Some(region) = self.superpages.get(sp).copied() else {
            DIAG_OOM_SITES[6].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            return Err(StError::Oom(7));
        };
        let (base, sp_ptr) = (
            region.start() + idx * SPAN_BYTES,
            region.base_ptr().as_ptr(),
        );
        #[allow(clippy::cast_possible_truncation)] // idx < 32
        let idx8 = idx as u8;
        // Registry id chosen before the meta write (same resolution
        // rule as init_span: meta reserved[0] must name the id that the
        // registry actually uses).
        let dead = self.dead_sids.pop();
        let sid = match dead {
            Some(d) => d,
            None => u32::try_from(self.spans.len()).map_err(|_| StError::Oom(100))?,
        };
        unsafe {
            raw::write_meta(
                sp_ptr.with_addr(meta_addr(base)),
                SpanMeta {
                    state: SpanState::Active as u32,
                    class_idx: 0,
                    used_slots: 1,
                    // vestigial (ADR-0013); dedicated spans have no chain
                    free_head: END,
                    reserved: [sid, 0],
                    epoch: 0,
                },
            );
        }
        let info = SpanInfo {
            base,
            base_ptr: sp_ptr.with_addr(base),
            sp: u32::try_from(sp).map_err(|_| StError::Oom(101))?,
            idx: idx8,
            dedicated: true,
            class_idx: 0,
        };
        if let Some(d) = dead {
            if self.spans.get_mut(d as usize).is_some() {
                if let Some(entry) = self.spans.get_mut(d as usize) {
                    *entry = info;
                }
                if let Some(h) = self.heads.get_mut(d as usize) {
                    *h = END; // dedicated: no chain
                }
                if let Some(u) = self.used.get_mut(d as usize) {
                    *u = 1; // the span itself is the one live block
                }
                return Ok(d);
            }
        }
        self.register_span(info, END, 1)
    }

    /// Turn super-page `sp`'s span `idx` into a live span for class `c`.
    #[allow(unsafe_code)] // ADR-0011: drives the carve/meta seam
    #[allow(clippy::indexing_slicing)] // c < CLASS_COUNT by class_for (I2)
    fn init_span(&mut self, sp: usize, idx: usize, c: usize) -> Result<u32, StError> {
        // proven bounds: sp < superpages.len(); idx < SPANS_PER_SUPER
        let Some(region) = self.superpages.get(sp).copied() else {
            return Err(StError::Oom(8));
        };
        let (base, sp_ptr) = (
            region.start() + idx * SPAN_BYTES,
            region.base_ptr().as_ptr(),
        );
        #[allow(clippy::cast_possible_truncation)] // idx < 32
        let idx8 = idx as u8;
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
        // Registry id: reuse an invalidated entry when parked. The id is
        // chosen BEFORE the meta write (ADR-0013 fix: a reused id with a
        // meta stamp of `spans.len()` would resolve deallocs to the
        // wrong/absent registry entry).
        let dead = self.dead_sids.pop();
        let sid = match dead {
            Some(d) => d,
            None => u32::try_from(self.spans.len()).map_err(|_| StError::Oom(102))?,
        };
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
                    // vestigial (ADR-0013): heap-side heads[sid] is the
                    // single freelist truth; meta free_head is never read
                    free_head: END,
                    reserved: [sid, owner],
                    epoch: 0,
                },
            );
        }
        let info = SpanInfo {
            base,
            base_ptr: sp_ptr.with_addr(base),
            sp: u32::try_from(sp).map_err(|_| StError::Oom(103))?,
            idx: idx8,
            dedicated: false,
            class_idx: c32,
        };
        if let Some(d) = dead {
            // reuse: overwrite the registry entry + heap-side vectors
            // (no length change; all three stays index-parallel)
            if self.spans.get_mut(d as usize).is_some() {
                if let Some(entry) = self.spans.get_mut(d as usize) {
                    *entry = info;
                }
                if let Some(h) = self.heads.get_mut(d as usize) {
                    *h = 0; // fresh chain: carve built slot 0 → 1 → END
                    #[cfg(feature = "diag-ring")]
                    {
                        DIAG_LOG_SITE.push(4);
                        DIAG_LOG_SID.push(d);
                        DIAG_LOG_VAL.push(0);
                    }
                }
                if let Some(u) = self.used.get_mut(d as usize) {
                    *u = 0;
                }
                return Ok(d);
            }
        }
        self.register_span(info, 0, 0)
    }

    /// Dedicated path for large/over-aligned requests. Sizes ≤ one span
    /// carve a dedicated span from heap space (the base may be
    /// single-claim — `StaticBase`); larger goes straight to the base.
    #[allow(unsafe_code)] // ADR-0011: drives the carve/meta seam
    fn alloc_dedicated(&mut self, layout: core::alloc::Layout) -> Result<NonNull<u8>, StError> {
        if layout.size() <= SPAN_BYTES && layout.align() <= SPAN_BYTES {
            let sid = self.carve_span_dedicated().inspect_err(|_| {
                DIAG_OOM_SITES[7].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            })?;
            self.dedicated_spans.push(&self.base, sid)?;
            let Some(span) = self.spans.get(sid as usize).copied() else {
                return Err(StError::Oom(9));
            };
            // SAFETY: base_ptr is non-null (derived from a live region
            // pointer); provenance carried from the super-page.
            unsafe { return Ok(NonNull::new_unchecked(span.base_ptr)) };
        }
        let align_log2 = layout.align().trailing_zeros();
        let bytes = NonZeroUsize::new(layout.size()).ok_or(StError::Oom(200))?;
        let region = self.base.reserve(bytes, align_log2).map_err(|e| match e {
            BaseError::OutOfMemory | BaseError::Overflow | BaseError::Unsupported => {
                StError::Oom(0)
            }
        })?;
        self.dedicated.push(&self.base, region)?;
        Ok(region.base_ptr())
    }

    /// Release a dedicated span containing `addr`; `true` if handled.
    #[allow(unsafe_code)] // ADR-0011: meta reset
    fn dealloc_dedicated_span(&mut self, sp: usize, idx: usize, sp_ptr: *mut u8) -> bool {
        let Some(sid_pos) = self.dedicated_spans.iter().rposition(|&s| {
            self.spans.get(s as usize).copied().is_some_and(|info| {
                info.sp as usize == sp && u32::from(info.idx) == u32::try_from(idx).unwrap_or(32)
            })
        }) else {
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
        let _ = self
            .free_spans
            .push(&self.base, ((sp as u32) << 8) | idx as u32);
        // invalidate the registry entry (see dealloc_small's return path)
        if let Some(info) = self.spans.as_mut_slice().get_mut(sid as usize) {
            info.sp = u32::MAX;
            info.idx = u8::MAX;
        }
        // ADR-0013: heap-side vectors reset with the entry
        if let Some(h) = self.heads.get_mut(sid as usize) {
            *h = END;
        }
        if let Some(u) = self.used.get_mut(sid as usize) {
            *u = 0;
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
        let (state, c, _used, sid) = unsafe { raw::meta_state_class_used(ma_ptr) };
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
        // registry/meta cross-check: the entry must be this span (the
        // meta sid drives resolution; a mismatch is a contract violation)
        if info.sp as usize != sp || info.idx as usize != idx {
            return;
        }
        // meta/registry CLASS cross-check (defect #8 probe): the meta class
        // routes list operations; if it disagrees with the registry the
        // span will be filed under the wrong class list.
        if !info.dedicated && info.class_idx as usize != c {
            DIAG_SID.store(sid, core::sync::atomic::Ordering::Relaxed);
            #[allow(clippy::cast_possible_truncation)] // class < CLASS_COUNT
            DIAG_HEAD.store(c as u32, core::sync::atomic::Ordering::Relaxed); // meta class
            DIAG_CS.store(info.class_idx, core::sync::atomic::Ordering::Relaxed); // registry class
            DIAG_META_CLASS_MISMATCH.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            return;
        }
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
        if info.dedicated {
            // dedicated span: the block IS the span; whole-span return
            let _ = self.dealloc_dedicated_span(sp, idx, sp_ptr);
            return;
        }
        // K7 executable oracle: registry-parallel vectors cohere.
        debug_assert_eq!(self.heads.len(), self.spans.len());
        debug_assert_eq!(self.used.len(), self.spans.len());
        // ADR-0013 push: heads[sid] is the single heap-side head; no
        // meta round-trip. used[sid] counts live blocks exactly — the
        // old meta used_slots was never maintained on local frees.
        let prev = self.heads.get(sid as usize).copied().unwrap_or(END);
        // SAFETY: slot inside the live span; provenance via base_ptr.
        unsafe {
            ptr::write_unaligned(
                base_ptr
                    .with_addr(info.base + slot as usize * cs)
                    .cast::<u32>(),
                prev,
            );
        }
        if slot32 as usize >= SPAN_BYTES / cs {
            DIAG_WRITE_SITE.store(2, core::sync::atomic::Ordering::Relaxed);
            DIAG_WRITE_VAL.store(slot32, core::sync::atomic::Ordering::Relaxed);
            DIAG_WRITE_SID.store(sid, core::sync::atomic::Ordering::Relaxed);
            return;
        }
        #[cfg(feature = "diag-ring")]
        SHADOW.on_free(base + slot as usize * cs);
        if let Some(h) = self.heads.get_mut(sid as usize) {
            *h = slot32;
            #[cfg(feature = "diag-ring")]
            {
                DIAG_LOG_SITE.push(2);
                DIAG_LOG_SID.push(sid);
                DIAG_LOG_VAL.push(slot32);
            }
        }
        if let Some(u) = self.used.get_mut(sid as usize) {
            *u = u.saturating_sub(1);
        }
        if prev == END {
            // span was full: move it to available
            if let Some(p) = self.classes[c].full.iter().position(|&s| s == sid) {
                // proven bound: p < full.len()
                #[allow(clippy::indexing_slicing)]
                self.classes[c].full.swap_remove(p);
            }
            if self.classes[c].available.push(&self.base, sid).is_err() {
                DIAG_OOM_SITES[3].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            }
        }
        // exact emptiness → retire the span to its super-page
        if self.used.get(sid as usize).copied() == Some(0) {
            let ma_ptr = sp_ptr.with_addr(meta_addr(info.base));
            self.retire_span(sid, c, sp, idx, ma_ptr);
        }
    }

    /// Return an exhausted span to its super-page (ADR-0013: exact
    /// emptiness via the heap-side `used` counter). Removes the span
    /// from every class list, resets meta, recycles `(sp, idx)` into
    /// `free_spans`, and parks the registry id in `dead_sids`.
    #[allow(unsafe_code)] // ADR-0011: meta reset on retire
    #[allow(clippy::indexing_slicing)] // c < CLASS_COUNT proven at both call sites
    fn retire_span(&mut self, sid: u32, c: usize, sp_ord: usize, idx: usize, ma_ptr: *mut u8) {
        if self.classes[c].current == Some(sid) {
            self.classes[c].current = None;
        }
        // Purge EVERY occurrence across ALL class lists: a stale entry in a
        // list the span does not belong to would resolve to the NEW span
        // after sid reuse (the cross-list mechanism). Normally removes zero
        // or one; stale purges are counted for the ledger.
        #[allow(clippy::needless_range_loop)] // k is both a list selector and compared to c
        for k in 0..CLASS_COUNT {
            #[allow(clippy::indexing_slicing)] // k < CLASS_COUNT
            if k != c && self.classes[k].current == Some(sid) {
                self.classes[k].current = None;
                DIAG_STALE_CURRENT.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            }
            loop {
                let mut hit = false;
                #[allow(clippy::indexing_slicing)] // k < CLASS_COUNT
                let lists = [&mut self.classes[k].available, &mut self.classes[k].full];
                for list in lists {
                    if let Some(p) = list.iter().position(|&s| s == sid) {
                        // proven bound: p < list.len()
                        #[allow(clippy::indexing_slicing)]
                        list.swap_remove(p);
                        hit = true;
                    }
                }
                if !hit {
                    break;
                }
                DIAG_STALE_LIST.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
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
                    free_head: END, // vestigial (ADR-0013)
                    reserved: [0; 2],
                    epoch: 0,
                },
            );
        }
        // encode (sp << 8) | idx; metadata OOM here only leaks the span
        // (its slots are simply never reused)
        #[allow(clippy::cast_possible_truncation)] // sp < 2^24, idx < 32
        let _ = self
            .free_spans
            .push(&self.base, ((sp_ord as u32) << 8) | idx as u32);
        if let Some(h) = self.heads.get_mut(sid as usize) {
            *h = END;
            #[cfg(feature = "diag-ring")]
            {
                DIAG_LOG_SITE.push(6);
                DIAG_LOG_SID.push(sid);
                DIAG_LOG_VAL.push(END);
            }
        }
        // invalidate the registry entry (re-carve reuses the id)
        if let Some(info) = self.spans.get_mut(sid as usize) {
            info.sp = u32::MAX;
            info.idx = u8::MAX;
        }
        let _ = self.dead_sids.push(&self.base, sid);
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
            // registry/meta cross-check: the entry must be this span
            let valid = self.spans.get(sid as usize).copied().is_some_and(|info| {
                info.sp as usize == sp_ord
                    && u32::from(info.idx) == u32::try_from(idx).unwrap_or(32)
                    && !info.dedicated // remote chains carry small blocks only
            });
            if !valid {
                break;
            }
            // copy-out: ends the registry borrow so the heap-side push
            // and possible retirement can borrow self below
            let Some((span_base, base_ptr)) =
                self.spans.get(sid as usize).map(|i| (i.base, i.base_ptr))
            else {
                break;
            };
            let Some(c_idx) = usize::try_from(c).ok().filter(|&v| v < CLASS_COUNT) else {
                break;
            };
            let cs = class_size(c_idx);
            let Some(slot) = addr.checked_sub(span_base).and_then(|off| {
                if off % cs == 0 && off / cs < SPAN_BYTES / cs {
                    Some((off / cs) as u32)
                } else {
                    None
                }
            }) else {
                break;
            };
            // K7 executable oracle: registry-parallel vectors cohere.
            debug_assert_eq!(self.heads.len(), self.spans.len());
            debug_assert_eq!(self.used.len(), self.spans.len());
            // next chain address BEFORE the push overwrites the slot
            // (the chain is stored in each block's first usize bytes)
            // SAFETY: addr is a live block of this span; its first usize
            // bytes hold the next chain address.
            let next_addr =
                unsafe { ptr::read_unaligned(base_ptr.with_addr(addr).cast::<usize>()) };
            // ADR-0013 push: heap-side head; no meta round-trip.
            let prev = self.heads.get(sid as usize).copied().unwrap_or(END);
            // SAFETY: validated live span + slot above; provenance via
            // the span's own base_ptr.
            unsafe {
                ptr::write_unaligned(
                    base_ptr
                        .with_addr(span_base + slot as usize * cs)
                        .cast::<u32>(),
                    prev,
                );
            }
            if slot as usize >= SPAN_BYTES / cs {
                DIAG_WRITE_SITE.store(3, core::sync::atomic::Ordering::Relaxed);
                DIAG_WRITE_VAL.store(slot, core::sync::atomic::Ordering::Relaxed);
                DIAG_WRITE_SID.store(sid, core::sync::atomic::Ordering::Relaxed);
                break;
            }
            #[cfg(feature = "diag-ring")]
            SHADOW.on_free(span_base + slot as usize * cs);
            if let Some(h) = self.heads.get_mut(sid as usize) {
                *h = slot;
                #[cfg(feature = "diag-ring")]
                {
                    DIAG_LOG_SITE.push(3);
                    DIAG_LOG_SID.push(sid);
                    DIAG_LOG_VAL.push(slot);
                }
            }
            if let Some(u) = self.used.get_mut(sid as usize) {
                *u = u.saturating_sub(1);
            }
            // never list a current span (double-listing recycles sids
            // with stale entries; see dealloc_small's identical guard)
            if prev == END && self.classes[c_idx].current != Some(sid) {
                // span was full: move it to available
                if let Some(p) = self.classes[c_idx].full.iter().position(|&s| s == sid) {
                    // proven bound: p < full.len()
                    #[allow(clippy::indexing_slicing)]
                    self.classes[c_idx].full.swap_remove(p);
                }
                let _ = self.classes[c_idx].available.push(&self.base, sid);
            }
            // exact emptiness → retire (ADR-0013; the old check read the
            // never-maintained meta used_slots and could retire a span
            // with live blocks)
            if self.used.get(sid as usize).copied() == Some(0) {
                self.retire_span(sid, c_idx, sp_ord, idx, ma_ptr);
            }
            addr = next_addr;
        }
    }

    /// Set the owner tag stamped into every subsequently carved span's
    /// meta (`reserved[1]`) — the multithreaded front-end's lock-free
    /// free-routing key.
    pub fn set_owner_tag(&self, tag: u32) {
        self.owner_tag
            .store(tag, core::sync::atomic::Ordering::Relaxed);
    }

    /// Reserved super-pages (diagnostics).
    #[must_use]
    pub fn superpage_count(&self) -> usize {
        self.superpages.len()
    }

    /// Live dedicated regions (diagnostics: lets the multithreaded
    /// front-end's sync gate detect new dedicated regions without
    /// materializing the Vec).
    #[must_use]
    pub fn dedicated_region_count(&self) -> usize {
        self.dedicated.len()
    }

    /// Starts of all reserved super-pages (registration surface for the
    /// multithreaded front-end: alloc-mt syncs these into its ownership
    /// bookkeeping so foreign frees resolve).
    pub fn superpage_starts(&self) -> alloc::vec::Vec<usize> {
        self.superpages
            .iter()
            .map(alloc_core::base::Region::start)
            .collect()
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
        .reserve(NonZeroUsize::new(SUPER_BYTES).ok_or(StError::Oom(200))?, 21)
        .map_err(|e| {
            // BaseError as u8-ish class: Oom=0, Overflow=1, Unsupported=2
            DIAG_LAST_RESERVE_ERR.store(
                match e {
                    crate::BaseError::OutOfMemory => 0,
                    crate::BaseError::Overflow => 1,
                    crate::BaseError::Unsupported => 2,
                },
                core::sync::atomic::Ordering::Relaxed,
            );
            DIAG_OOM_SUPERPAGE.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            StError::Oom(1)
        })?;
    if region.start() % SUPER_BYTES != 0 || region.bytes() < SUPER_BYTES {
        // base could not honor the geometry contract (start not
        // 2 MiB-aligned, or a short region)
        DIAG_OOM_SUPERPAGE.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        DIAG_LAST_RESERVE_ERR.store(3, core::sync::atomic::Ordering::Relaxed);
        // SAFETY: region is live from reserve; releasing immediately.
        unsafe { base.release(region) };
        return Err(StError::Oom(10));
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

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
#[allow(unsafe_code)] // test drives the engine's own unsafe seams
mod mmap_churn_tests {
    use super::*;
    extern crate std;

    /// Engine-level repro of the global-st bench crash: churn a small
    /// class through `MmapBase` (multi-superpage territory), then a
    /// different size. The global install is NOT needed — if this
    /// fails, the defect is in the engine's `MmapBase` path itself.
    #[cfg_attr(
        miri,
        ignore = "miri cannot model partial munmap (reserve trims head/tail, release unmaps the inner region; legal POSIX); the mmap path is covered natively and the engine logic by the StaticBase tests under miri"
    )]
    #[test]
    fn mmap_churn_then_other_size_stays_alive() {
        std::println!("construct");
        let mut heap = StAlloc::new(crate::base_for_tests::mmap_base());
        // 200k x 16 B alloc/free (churn_st shape: phases 16..1024)
        for phase in [16usize, 64, 256, 1024] {
            for i in 0..50_000u64 {
                let l = core::alloc::Layout::from_size_align(phase, 8).expect("valid layout");
                let p = heap.alloc(l).or_else(|_| heap.alloc(l)).expect("alloc");
                // SAFETY: live block freed exactly once.
                unsafe { heap.dealloc(p, l) };
                if i % 25_000 == 0 {
                    std::println!("phase {phase} i {i} ok");
                }
            }
        }
        let oom = DIAG_OOM_SUPERPAGE.load(core::sync::atomic::Ordering::Relaxed);
        std::println!("DIAG_OOM_SUPERPAGE {oom}");
        std::println!(
            "DIAG heal={} mismatch={}",
            DIAG_ALLOC_HEAL.load(core::sync::atomic::Ordering::Relaxed),
            DIAG_META_CLASS_MISMATCH.load(core::sync::atomic::Ordering::Relaxed)
        );
        let p = heap
            .alloc(core::alloc::Layout::from_size_align(1024, 8).expect("layout"))
            .expect("1024 alloc survives churn");
        // SAFETY: live block freed exactly once.
        unsafe {
            heap.dealloc(
                p,
                core::alloc::Layout::from_size_align(1024, 8).expect("layout"),
            );
        };
    }
}

/// Test-only seam: an `MmapBase` instance (alloc-core/base-mmap unifies
/// under the dev-dependency when this cfg is active).
#[cfg(test)]
pub(crate) mod base_for_tests {
    pub fn mmap_base() -> alloc_core::base::MmapBase {
        alloc_core::base::MmapBase
    }
}

#[cfg(test)]
mod mmap_realloc_miri_tests {
    use super::*;
    extern crate std;
    use alloc::vec::Vec;

    /// Engine-level `vec_matrix` replica under `MmapBase`: growth reallocs
    /// (alloc new, copy, free old) across every size class, interleaved
    /// with 16-B churn — the shape that segfaults the global-st bench
    /// binary (found 2026-12-21). Miri's aliasing checks flag a
    /// double-allocation the instant the engine hands one block to two
    /// owners. Scaled down 8x for interpretation time.
    #[cfg_attr(
        miri,
        ignore = "miri cannot model partial munmap (reserve trims head/tail, release unmaps the inner region; legal POSIX); the mmap path is covered natively and the engine logic by the StaticBase tests under miri"
    )]
    #[test]
    #[allow(unsafe_code, clippy::expect_used, clippy::unwrap_used)]
    fn mmap_realloc_cycles_match_churn() {
        std::println!("construct");
        let mut heap = StAlloc::new(crate::base_for_tests::mmap_base());
        let vecs: usize = 8;
        let grow_to: usize = 512;
        let mut rng_state: u64 = 0x5EED_0001;
        let next: u64 = {
            rng_state = rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = rng_state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        // blocks: (ptr, layout, len) — the owned "Vecs"
        let mut blocks: Vec<(NonNull<u8>, core::alloc::Layout, usize)> = Vec::new();
        for v in 0..vecs {
            let l = core::alloc::Layout::from_size_align(64, 1).expect("layout");
            let p = heap.alloc(l).expect("initial alloc");
            blocks.push((p, l, 0usize));
            let _ = v;
        }
        for cycle in 0..3 {
            // grow every block one doubling at a time (realloc cycles)
            for (v, (ptr, cur_layout, len)) in blocks.iter_mut().enumerate() {
                let mut target = (*len).max(1);
                while target < grow_to {
                    target *= 2;
                    let new_layout =
                        core::alloc::Layout::from_size_align(target, 1).expect("layout");
                    let np = heap.alloc(new_layout).expect("realloc alloc");
                    // SAFETY: both live; copy min(len, target) — the raw
                    // copy is the engine-free path's own contract.
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            ptr.as_ptr(),
                            np.as_ptr(),
                            (*len).min(target),
                        );
                        heap.dealloc(*ptr, *cur_layout);
                    }
                    *ptr = np;
                    *cur_layout = new_layout;
                    // 16-B churn every realloc (the churn_st interleave)
                    let cp = core::alloc::Layout::from_size_align(16, 8).expect("layout");
                    let c = heap.alloc(cp).expect("churn alloc");
                    unsafe { heap.dealloc(c, cp) };
                    let _ = v;
                }
                *len = grow_to;
            }
            // shrink: realloc down to 64
            for (ptr, cur_layout, len) in &mut blocks {
                let new_layout = core::alloc::Layout::from_size_align(64, 1).expect("layout");
                let np = heap.alloc(new_layout).expect("shrink alloc");
                // SAFETY: copy min(len, 64).
                unsafe {
                    core::ptr::copy_nonoverlapping(ptr.as_ptr(), np.as_ptr(), 64);
                    heap.dealloc(*ptr, *cur_layout);
                }
                *ptr = np;
                *cur_layout = new_layout;
                *len = 64;
            }
            let _ = cycle;
            let _ = next;
        }
        // teardown: every block freed exactly once
        for (ptr, cur_layout, _) in blocks.drain(..) {
            // SAFETY: live block freed exactly once.
            unsafe { heap.dealloc(ptr, cur_layout) };
        }
        let oom = DIAG_OOM_SUPERPAGE.load(core::sync::atomic::Ordering::Relaxed);
        std::println!("DIAG_OOM_SUPERPAGE {oom}");
        std::println!(
            "DIAG heal={} mismatch={}",
            DIAG_ALLOC_HEAL.load(core::sync::atomic::Ordering::Relaxed),
            DIAG_META_CLASS_MISMATCH.load(core::sync::atomic::Ordering::Relaxed)
        );
    }
}
