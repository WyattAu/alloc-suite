//! The slot-freelist seam — alloc-st's audited `unsafe` (ADR-0011).
//!
//! Budget: the functions below (freelist pop/push/carve + meta
//! read/write). Everything else in alloc-st is safe code over addresses.
//!
//! **Provenance discipline (miri-clean)**: every function takes a
//! provenance-carrying `*mut u8` (derived from the super-page's
//! `Region::base_ptr()`) and derives interior pointers with
//! `with_addr` — never integer casts. Miri therefore validates the
//! entire engine.

use core::ptr;

use alloc_core::superpage::SpanMeta;

/// End-of-freelist marker (slot-index space).
pub const END: u32 = u32::MAX;







/// Read `(state, class_idx, used_slots, span_id)` in one pass.
/// `span_id` is the registry index written at carve (`reserved[0]`).
///
/// # Safety
/// `meta_ptr` must be the provenance-carrying metadata address of a
/// live span (`super_base + idx·32`) — NOT the span base.
#[allow(unsafe_code)] // ADR-0011 budget: read-side of seam 4/4
#[allow(clippy::indexing_slicing, clippy::cast_possible_truncation)] // meta fields proven by I6
pub unsafe fn meta_state_class_used(meta_ptr: *mut u8) -> (u32, u32, u32, u32) {
    // SAFETY: meta_ptr is the metadata address inside a live super-page;
    // provenance via with_addr from the super-page pointer; holds a
    // SpanMeta (32 B, align 8).
    let m = unsafe { ptr::read_unaligned(meta_ptr.cast::<SpanMeta>()) };
    (m.state, m.class_idx, m.used_slots, m.reserved[0])
}

/// Write a full `SpanMeta` (carve/free transitions).
///
/// # Safety
/// # Safety
/// `meta_ptr` must be the metadata address of a live span, derived from
/// the super-page's provenance-carrying pointer via `with_addr`.
#[allow(unsafe_code)] // ADR-0011 seam 4/4
pub unsafe fn write_meta(meta_ptr: *mut u8, meta: SpanMeta) {
    // SAFETY: meta_ptr is 32-byte aligned (super-page base + 32 B
    // stride) and inside the metadata span; full struct written.
    unsafe { ptr::write_unaligned(meta_ptr.cast::<SpanMeta>(), meta) }
}

/// Read a full `SpanMeta` at `meta_ptr`.
///
/// # Safety
/// `meta_ptr` must be the metadata address of a live span, derived via
/// `with_addr` from the super-page's provenance-carrying pointer.
#[allow(unsafe_code)] // ADR-0011 budget: read-side of seam 4/4
pub unsafe fn read_meta(meta_ptr: *mut u8) -> SpanMeta {
    // SAFETY: see write_meta.
    unsafe { ptr::read_unaligned(meta_ptr.cast::<SpanMeta>()) }
}

/// Build a span's initial freelist: slots `0..slots`, chained in order.
///
/// # Safety
/// `base` provenance-carrying span base; the span is freshly carved (no
/// live allocations — writes land in free slots only);
/// `cs * slots <= SPAN_BYTES`.
#[allow(unsafe_code)] // ADR-0011 budget: carve-time chain build
pub unsafe fn carve_span_freelist(base: *mut u8, cs: usize, slots: usize) {
    let mut k = 0usize;
    while k + 1 < slots {
        let addr = base.addr() + k * cs;
        // SAFETY: addr inside the fresh span (k < slots, k*cs+k+cs ≤
        // SPAN_BYTES by construction); free slots are allocator-owned.
        unsafe {
            #[allow(clippy::cast_possible_truncation)] // k+1 ≤ slots ≤ 16k fits u32
            ptr::write_unaligned(base.with_addr(addr).cast::<u32>(), (k + 1) as u32);
        }
        k += 1;
    }
    // SAFETY: last slot — chain end.
    unsafe {
        ptr::write_unaligned(base.with_addr(base.addr() + k * cs).cast::<u32>(), END);
    }
}
