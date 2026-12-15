//! `StaticBase` model tests — 100% safe, runs natively and under wasmtime
//! (wasm32-wasip1, io-lanes rule: wasm tests where a runner exists).

// Test ergonomics: expect/panic are the assertion mechanism in tests;
// the workspace denies them for library code only.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use core::sync::atomic::AtomicU8;
use core::num::NonZeroUsize;

use alloc_core::base::{BaseAlloc, BaseError, StaticBase};

static CHUNK: [AtomicU8; 4096] = [const { AtomicU8::new(0) }; 4096];


/// Test helper: `NonZeroUsize::new` unwrapped (test-file allow covers expect).
fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).expect("test constants are nonzero")
}
#[test]
fn staticbase_single_claim_contract() {
    let base = StaticBase::wrap(&CHUNK).expect("static chunk wraps");
    let r = base
        .reserve(nz(1024), 8)
        .expect("first claim succeeds");
    assert_eq!(r.bytes(), CHUNK.len(), "static base claims the whole chunk");
    assert_eq!(r.start(), CHUNK.as_ptr().addr(), "region starts at chunk");
    assert!(r.contains(CHUNK.as_ptr().addr()));
    assert_eq!(
        base.reserve(nz(1), 8),
        Err(BaseError::OutOfMemory),
        "second claim refused"
    );
}

#[test]
fn staticbase_alignment_and_bounds() {
    static SMALL: [AtomicU8; 128] = [const { AtomicU8::new(0) }; 128];
    let base = StaticBase::wrap(&SMALL).expect("wraps");
    // over-request refuses without claiming
    assert_eq!(base.reserve(nz(4096), 8), Err(BaseError::OutOfMemory));
    // v0 semantics: align is advisory — the claim succeeds regardless of
    // the static's own alignment (the carver aligns within the chunk)
    let r = base.reserve(nz(64), 21).expect("claim after refusal");
    assert_eq!(r.bytes(), 128);
    // second claim refused
    assert_eq!(base.reserve(nz(1), 8), Err(BaseError::OutOfMemory));
}

#[test]
fn staticbase_empty_refuses() {
    static EMPTY: [AtomicU8; 0] = [];
    assert!(StaticBase::wrap(&EMPTY).is_none(), "empty chunk is not a base");
}

#[test]
fn region_handles_are_total() {
    use alloc_core::base::Region;
    assert!(Region::new(usize::MAX, nz(1)).is_none(), "overflow");
    let r = Region::new(4096, nz(256)).expect("valid");
    assert_eq!(r.start(), 4096);
    assert_eq!(r.end(), 4352);
    assert!(r.contains(4351));
    assert!(!r.contains(4352));
    assert!(!r.contains(4095));
    // zero length is the None case of Region::new itself (the point of
    // the test — so no nz() helper here)
    // zero length is rejected one layer below: NonZeroUsize::new(0) is
    // None, so Region::new can never see it (the point of the test)
    assert!(NonZeroUsize::new(0).is_none(), "zero length refused at nz layer");
}
