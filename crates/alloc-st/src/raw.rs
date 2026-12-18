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

use core::mem::offset_of;
use core::ptr;

use alloc_core::superpage::{meta_addr, SpanMeta};

/// End-of-freelist marker (slot-index space).
pub const END: u32 = u32::MAX;

/// Pop the head slot from a span's freelist.
/// Returns `(slot, exhausted)` — `exhausted` when the freelist emptied.
/// Contract: the span's `free_head != END` (callers guarantee: the span
/// is on a current/available list).
///
/// # Safety
/// `base` must be the provenance-carrying base pointer of a live span
/// owned by the caller, `cs` its class size; every derived address is
/// inside that span.
#[allow(unsafe_code)] // ADR-0011 seam 1/4
pub unsafe fn pop_slot(base: *mut u8, cs: usize) -> (u32, bool) {
    // meta lives at super_base + idx*32 (I6) — never at the span base,
    // which is slot 0's payload.
    let meta_addr_abs = meta_addr(base.addr());
    let head_ptr = base.with_addr(meta_addr_abs + offset_of!(SpanMeta, free_head));
    let slot_int = base.addr();
    // SAFETY: head_ptr is inside this super-page's metadata span (I6),
    // 4-byte aligned by construction, and holds a `u32` written by
    // carve_span_freelist/push_slot. Provenance via `with_addr` from the
    // super-page pointer.
    let head = unsafe { ptr::read_unaligned(head_ptr.cast::<u32>()) };
    debug_assert!(
        head != END && (head as usize) * cs < alloc_core::superpage::SPAN_BYTES,
        "pop_slot: corrupt chain head {head} (cs {cs}, base {:#x})",
        base.addr()
    );
    // SAFETY: slot_ptr is inside the span (head < slots by freelist
    // construction) and holds the next-index u32 written on push/carve.
    let next = unsafe { ptr::read_unaligned(base.with_addr(slot_int + head as usize * cs).cast::<u32>()) };
    // SAFETY: head_ptr contract as above.
    unsafe { ptr::write_unaligned(head_ptr.cast::<u32>(), next) };
    let used_int = meta_addr_abs + offset_of!(SpanMeta, used_slots);
    // SAFETY: inside metadata span, 4-byte aligned, holds u32.
    let used = unsafe { ptr::read_unaligned(base.with_addr(used_int).cast::<u32>()) };
    // SAFETY: same.
    unsafe { ptr::write_unaligned(base.with_addr(used_int).cast::<u32>(), used.saturating_add(1)) };
    (head, next == END)
}

/// Read a span's cached freelist head (meta `free_head` field).
///
/// # Safety
/// `base` must be a provenance-carrying span base pointer (live span).
#[must_use]
#[allow(unsafe_code)] // ADR-0011 budget: read-side of seam 4/4
pub unsafe fn read_free_head(base: *mut u8) -> u32 {
    let head_int = meta_addr(base.addr()) + offset_of!(SpanMeta, free_head);
    // SAFETY: inside metadata span, 4-byte aligned, holds u32.
    unsafe { ptr::read_unaligned(base.with_addr(head_int).cast::<u32>()) }
}

/// Push a slot back onto its span's freelist. Returns `was_full`
/// (`true` when the freelist was empty before the push — the span was
/// on a full list).
///
/// # Safety
/// `base`/`cs` as for `pop_slot`; `slot` must be `< SPAN_BYTES / cs` and
/// currently allocated in this span.
#[allow(unsafe_code)] // ADR-0011 seam 2/4
pub unsafe fn push_slot(base: *mut u8, cs: usize, slot: u32) -> bool {
    let meta_ptr = base.with_addr(meta_addr(base.addr()));
    let head_ptr = base.with_addr(meta_ptr.addr() + offset_of!(SpanMeta, free_head));
    // SAFETY: head_ptr contract as in pop_slot.
    let prev = unsafe { ptr::read_unaligned(head_ptr.cast::<u32>()) };
    debug_assert!(
        (slot as usize) * cs < alloc_core::superpage::SPAN_BYTES,
        "push_slot: slot {slot} outside span (cs {cs}, base {:#x})",
        base.addr()
    );
    let slot_ptr = base.with_addr(base.addr() + slot as usize * cs);
    // SAFETY: slot_ptr inside the span; the slot is being freed (caller
    // contract) — writing the chain pointer into it is the freelist
    // representation.
    unsafe { ptr::write_unaligned(slot_ptr.cast::<u32>(), prev) };
    // SAFETY: head_ptr contract as in pop_slot.
    unsafe { ptr::write_unaligned(head_ptr.cast::<u32>(), slot) };
    let used_int = meta_ptr.addr() + offset_of!(SpanMeta, used_slots);
    // SAFETY: inside metadata span, holds u32.
    let used = unsafe { ptr::read_unaligned(base.with_addr(used_int).cast::<u32>()) };
    // SAFETY: same.
    unsafe { ptr::write_unaligned(base.with_addr(used_int).cast::<u32>(), used.saturating_sub(1)) };
    prev == END
}

/// Push a slot onto a NON-current span's freelist (meta-resident head).
///
/// # Safety
/// `base`/`cs` as for `pop_slot`; `slot` currently allocated in this span.
#[allow(unsafe_code)] // ADR-0011 seam 2/4
pub unsafe fn push_meta_slot(base: *mut u8, cs: usize, slot: u32) {
    let head_int = meta_addr(base.addr()) + offset_of!(SpanMeta, free_head);
    let head_ptr = base.with_addr(head_int);
    // SAFETY: head_ptr contract as in pop_slot.
    let prev = unsafe { ptr::read_unaligned(head_ptr.cast::<u32>()) };
    let slot_ptr = base.with_addr(base.addr() + slot as usize * cs);
    // SAFETY: slot_ptr inside the span; the slot is being freed (caller
    // contract) — writing the chain pointer into it is the freelist
    // representation.
    unsafe { ptr::write_unaligned(slot_ptr.cast::<u32>(), prev) };
    // SAFETY: head_ptr contract as in pop_slot.
    unsafe { ptr::write_unaligned(head_ptr.cast::<u32>(), slot) };
}

/// Read the live-slot count of a span.
///
/// # Safety
/// `base` must be a provenance-carrying span base pointer (live span).
#[allow(unsafe_code)] // ADR-0011 seam 3/4
pub unsafe fn used_slots(base: *mut u8) -> u32 {
    let used_int = meta_addr(base.addr()) + offset_of!(SpanMeta, used_slots);
    // SAFETY: inside metadata span, 4-byte aligned, holds u32.
    unsafe { ptr::read_unaligned(base.with_addr(used_int).cast::<u32>()) }
}

/// Read a span's state discriminant (0 = Free, 2 = Active).
///
/// # Safety
/// `base` must be a provenance-carrying span base pointer (live span).
#[allow(unsafe_code)] // ADR-0011 budget: read-side of seam 4/4
pub unsafe fn state_of(base: *mut u8) -> u32 {
    // SAFETY: inside metadata span, 4-byte aligned, holds u32.
    unsafe { ptr::read_unaligned(base.with_addr(meta_addr(base.addr()) + offset_of!(SpanMeta, state)).cast::<u32>()) }
}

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
