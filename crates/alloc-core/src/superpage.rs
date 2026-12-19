//! Super-page / span geometry and O(1) metadata addressing.
//!
//! Every address inside a 2 MiB-aligned super-page resolves to its span
//! metadata by masking alone (I3–I6): no global tables, no lookups, and
//! — because span 0 of each super-page holds the metadata for all 32
//! spans — no additional indirection. The math is total, panic-free, and
//! safe; the later mmap seam (audited `unsafe`, S1.03 second half) only
//! turns these addresses into references.

/// Super-page size: 2 MiB. THP-friendly (madvise-collapsible) per roadmap
/// 3.01.
pub const SUPER_BYTES: usize = 2 * 1024 * 1024;

/// log2 of the span size. Const so masks derive from one constant.
pub const SPAN_BITS: u32 = 16;

/// Span size: 64 KiB.
pub const SPAN_BYTES: usize = 1 << SPAN_BITS;

/// Spans per super-page: 32.
pub const SPANS_PER_SUPER: usize = SUPER_BYTES / SPAN_BYTES;

/// Span 0 of every super-page is reserved for metadata (never allocated).
pub const META_SPAN: usize = 0;

/// One span's metadata. Fixed 32-byte layout (`u32`×4 + `u64` + padding)
/// so offsets stay provable and cache-line friendly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct SpanMeta {
    /// [`SpanState`] discriminant (u32 for fixed layout).
    pub state: u32,
    /// Size-class index when `state == ACTIVE`; otherwise 0.
    pub class_idx: u32,
    /// Live-slot count when active (drives span reclamation).
    pub used_slots: u32,
    /// Free-list head slot index (`u32::MAX` = empty).
    pub free_head: u32,
    /// Spare (reserved): future owner tag / flags. Kept explicit so the
    /// struct is exactly 32 B — no compiler-dependent padding.
    pub reserved: [u32; 2],
    /// Epoch: bump on span state change; ABA guard for later lock-free
    /// paths (alloc-mt, S2.02+).
    pub epoch: u64,
}

/// Compile-time layout facts (I6).
const _: () = assert!(
    core::mem::size_of::<SpanMeta>() == 32,
    "SpanMeta must stay 32 B"
);
const _: () = assert!(
    core::mem::align_of::<SpanMeta>() <= 8,
    "SpanMeta align <= 8"
);

/// Bytes of metadata for one super-page: 32 spans × 32 B = 1 KiB, well
/// inside the 64 KiB metadata span.
pub const META_BYTES: usize = core::mem::size_of::<SpanMeta>() * SPANS_PER_SUPER;

/// Span state machine (free → reserved → active → free). Transitions are
/// owned by alloc-st/alloc-mt (S1.09+, S2.01+); this substrate only
/// names the states and stores them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum SpanState {
    /// Not carved; belongs to the base allocator.
    Free = 0,
    /// Carved from a super-page, not yet serving a class.
    Reserved = 1,
    /// Serving a size class (metadata `class_idx` valid).
    Active = 2,
}

/// Base address of the super-page containing `addr` (I5: multiple of
/// [`SUPER_BYTES`]).
#[must_use]
pub const fn superpage_base(addr: usize) -> usize {
    addr & !(SUPER_BYTES - 1)
}

/// Span index of `addr` within its super-page (I3: < [`SPANS_PER_SUPER`]).
#[must_use]
pub const fn span_index(addr: usize) -> usize {
    (addr >> SPAN_BITS) & (SPANS_PER_SUPER - 1)
}

/// Base address of the span containing `addr` (I4: `≤ addr`, and
/// `addr − base < SPAN_BYTES`).
#[must_use]
pub const fn span_base(addr: usize) -> usize {
    superpage_base(addr) | (span_index(addr) << SPAN_BITS)
}

/// `true` when `addr` falls in a metadata span (never allocated).
#[must_use]
pub const fn is_meta_span(addr: usize) -> bool {
    span_index(addr) == META_SPAN
}

/// Offset of span `idx`'s metadata within the super-page (I6: <
/// [`META_BYTES`], and the whole table fits the metadata span).
#[must_use]
pub const fn meta_offset(idx: usize) -> usize {
    idx * core::mem::size_of::<SpanMeta>()
}

/// Address of the metadata for the span containing `addr` (I6). Callers
/// only dereference this after the mmap seam has validated the super-page
/// is ours — the substrate guarantees the arithmetic bounds only.
#[must_use]
pub const fn meta_addr(addr: usize) -> usize {
    superpage_base(addr) + meta_offset(span_index(addr))
}
