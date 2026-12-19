//! # alloc-core
//!
//! Substrate for the alloc-suite (roadmap S1.03, under ADR-0000:
//! construction during G0 lock is allowed; performance claims are not —
//! this crate makes none).
//!
//! The math substrate (class, superpage) is pure safe integer arithmetic:
//! no allocation, no OS calls, no std, total functions only. The OS seam
//! ([`base::MmapBase`], feature `base-mmap`, cfg(unix)) carries the
//! suite's only audited `unsafe` — scoped, counted, and justified in
//! docs/adr/ADR-0007; the crate root denies `unsafe_code` so nothing
//! outside the budget compiles. The invariant table
//! (docs/INVARIANTS.md) is the spec: each invariant has a model test
//! here plus a kani-ready form for S1.04.
//!
//! Geometry (ADR-0002 will finalize; these are the provisional constants
//! every module already derives from, so re-geometry is one-file work):
//!
//! - super-page: 2 MiB, THP-friendly (roadmap 3.01)
//! - span: 64 KiB → 32 spans per super-page
//! - span 0 of every super-page is reserved for metadata; all span
//!   metadata lives there, so `ptr → meta` is masking arithmetic —
//!   O(1), no global tables, provable bounds (I3–I6).

#![no_std]
#![deny(unsafe_code)]

pub mod base;
pub mod class;
pub mod superpage;

#[cfg(kani)]
pub mod verify;

/// Compile-time invariant assertions — the cheap half of the invariant
/// table (the rest lives in docs/INVARIANTS.md + model tests).
mod const_invariants {
    use crate::class::{CLASSES, MAX_SMALL, MIN_ALIGN};
    use crate::superpage::{META_BYTES, SPANS_PER_SUPER, SPAN_BYTES};

    const _: () = assert!(CLASSES.len() >= 8, "class table must cover real workloads");
    const _: () = assert!(MAX_SMALL <= SPAN_BYTES, "small classes must fit one span");
    const _: () = assert!(
        MIN_ALIGN <= crate::class::class_size(0),
        "min align must be serveable"
    );
    const _: () = assert!(
        META_BYTES <= SPAN_BYTES,
        "metadata must fit the reserved metadata span"
    );
    const _: () = assert!(
        SPANS_PER_SUPER * SPAN_BYTES == 2 * 1024 * 1024,
        "super-page geometry must be exactly 2 MiB"
    );
}
