//! alloc-st basic behavior: carve, alloc, free, span recycle, large path.
//! Backed by `StaticBase` over a per-test 2 MiB-aligned leaked chunk — no
//! OS calls beyond the setup allocation, so these run natively, under
//! wasmtime, and under miri. (Per-test backing: tests run as threads in
//! one process; a shared static would let concurrent tests corrupt each
//! other's heap state.)

// Test ergonomics: expect is the assertion mechanism in tests.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
#![allow(clippy::cast_possible_truncation)] // pattern indices are small
                                            // NOTE: these tests drive StaticBase directly (no global wrapper). If a
                                            // future test installs GlobalStAlloc, the suite MUST run with
                                            // --test-threads=1: the global allocator is single-threaded by contract
                                            // (REQ-ST-005; parallel harness threads racing it corrupt the registry —
                                            // observed 2026-12-16, diagnostic panic fired with full values).

use core::sync::atomic::AtomicU8;

use alloc_core::base::StaticBase;
use alloc_st::StAlloc;

/// 2 MiB-aligned, zeroed, leaked-for-'static backing (fresh per call).
/// 4 MiB: one 2 MiB super-page plus metadata room (the 2 MiB
/// single-chunk embedded config is S3.12's problem, not the engine's).
fn aligned_backing() -> &'static [AtomicU8] {
    let layout = std::alloc::Layout::from_size_align(4 * 1024 * 1024, 4 * 1024 * 1024)
        .expect("valid Layout");
    // SAFETY: nonzero size; alloc_zeroed returns a valid zeroed block or
    // null (asserted); the block is deliberately leaked for 'static and
    // never aliased mutably elsewhere.
    let p = unsafe { std::alloc::alloc_zeroed(layout) };
    assert!(!p.is_null(), "backing allocation");
    // SAFETY: p is a live allocation of exactly this size/align, zeroed;
    // AtomicU8 has the layout of u8 and any bit pattern is valid.
    unsafe { std::slice::from_raw_parts(p.cast::<AtomicU8>(), 4 * 1024 * 1024) }
}

fn heap() -> StAlloc<StaticBase> {
    StAlloc::new(StaticBase::wrap(aligned_backing()).expect("backing wraps"))
}

fn layout(size: usize, align: usize) -> core::alloc::Layout {
    core::alloc::Layout::from_size_align(size, align).expect("valid layout")
}

#[test]
fn alloc_returns_distinct_live_addresses() {
    let mut heap = heap();
    let a = heap.alloc(layout(64, 8)).expect("a");
    let b = heap.alloc(layout(64, 8)).expect("b");
    assert_ne!(a.as_ptr().addr(), b.as_ptr().addr());
    // SAFETY: live allocations from this heap.
    unsafe {
        a.as_ptr().write_bytes(0xAA, 64);
        b.as_ptr().write_bytes(0xBB, 64);
        assert_eq!(*a.as_ptr(), 0xAA, "a intact");
        assert_eq!(*b.as_ptr(), 0xBB, "b intact");
    }
}

#[test]
fn free_then_realloc_reuses_the_slot() {
    let mut heap = heap();
    let a = heap.alloc(layout(128, 8)).expect("a");
    let a_addr = a.as_ptr().addr();
    // SAFETY: live allocation.
    unsafe { heap.dealloc(a, layout(128, 8)) };
    let b = heap.alloc(layout(128, 8)).expect("b");
    assert_eq!(b.as_ptr().addr(), a_addr, "LIFO reuse: same slot returned");
}

#[test]
fn span_exhaustion_carves_a_new_span() {
    let mut heap = heap();
    // class of 64 B: 64 KiB / 64 = 1024 slots per span
    let mut ptrs = Vec::new();
    for _ in 0..1100 {
        ptrs.push(heap.alloc(layout(64, 8)).expect("alloc across spans"));
    }
    for pair in ptrs.windows(2) {
        let first = pair.first().map(|p| p.as_ptr().addr());
        let second = pair.last().map(|p| p.as_ptr().addr());
        if let (Some(f), Some(l)) = (first, second) {
            assert_ne!(f, l);
        }
    }
    assert!(heap.superpage_count() >= 1);
    // free everything, then realloc: must recycle
    for p in ptrs {
        // SAFETY: live allocations, freed exactly once.
        unsafe { heap.dealloc(p, layout(64, 8)) };
    }
    let _ = heap.alloc(layout(64, 8)).expect("recycled");
}

#[test]
fn class_separation_via_span_meta() {
    let mut heap = heap();
    let small = heap.alloc(layout(16, 8)).expect("16 B");
    let mid = heap.alloc(layout(256, 8)).expect("256 B");
    assert_ne!(small.as_ptr().addr(), mid.as_ptr().addr());
    // write to both; neither corrupts the other
    // SAFETY: live allocations.
    unsafe {
        small.as_ptr().write_bytes(0x11, 16);
        mid.as_ptr().write_bytes(0x22, 256);
        assert_eq!(*small.as_ptr(), 0x11);
        assert_eq!(*mid.as_ptr(), 0x22);
    }
}

#[test]
fn large_objects_take_the_dedicated_path() {
    let mut heap = heap();
    let big = heap
        .alloc(layout(8192, 8))
        .expect("large alloc (> MAX_SMALL)");
    assert_ne!(big.as_ptr().addr(), 0);
    // SAFETY: live allocation.
    unsafe { big.as_ptr().write_bytes(0x5A, 8192) };
    let over_aligned = heap.alloc(layout(128, 8192)).expect("over-aligned");
    assert_eq!(over_aligned.as_ptr().addr() % 8192, 0, "alignment honored");
    // SAFETY: live allocations, freed exactly once.
    unsafe {
        heap.dealloc(big, layout(8192, 8));
        heap.dealloc(over_aligned, layout(128, 8192));
    }
    // reallocation succeeds after frees
    let _ = heap
        .alloc(layout(8192, 8))
        .expect("dedicated path recycled");
}

#[test]
fn dedicated_spans_recycle_without_growth() {
    // REQ-ST-003 regression: dedicated spans (<= one span, carved per
    // large block) previously leaked on free (found 2026-12-17 via
    // suite_peak_rss_kb: 5.2 GB in the mixed campaign). 40 cycles of
    // 8 KiB alloc/free must recycle the same span, not exhaust the
    // super-page's 31 free spans.
    let mut heap = heap();
    for cycle in 0..40 {
        let p = heap
            .alloc(layout(8192, 8))
            .unwrap_or_else(|e| panic!("cycle {cycle}: {e:?}"));
        // SAFETY: live allocation; pattern-check.
        unsafe { p.as_ptr().write_bytes(0x77, 8192) };
        // SAFETY: live allocation freed exactly once.
        unsafe { heap.dealloc(p, layout(8192, 8)) };
    }
    assert!(
        heap.superpage_count() <= 2,
        "dedicated spans must recycle, not grow: {} superpages",
        heap.superpage_count()
    );
}

#[test]
fn available_spans_are_consumed_not_accumulated() {
    // ADR-0013 regression (defect 2): `available` was push-only —
    // alloc always carved fresh spans while freed-but-not-empty spans
    // sat on the available list forever. Fill a span (4096 B class =
    // 16 slots/span), retire it via frees, re-alloc, and confirm the
    // allocator never reserves a second super-page.
    let mut heap = heap();
    let l = layout(4096, 8);
    let mut blocks = Vec::new();
    for _ in 0..16 {
        blocks.push(heap.alloc(l).expect("alloc in fresh span"));
    }
    // one more allocation must carve a second span (first is full)
    let extra = heap.alloc(l).expect("alloc second span");
    // free every block of the first span -> span retires to free_spans
    for b in blocks.drain(..) {
        // SAFETY: live block, freed exactly once
        unsafe { heap.dealloc(b, l) };
    }
    // alloc again: the recycled span serves — no new super-page
    let b1 = heap.alloc(l).expect("alloc from recycled span");
    assert_eq!(heap.superpage_count(), 1, "no growth after recycle");
    // free the extra + b1: both spans become empty -> retire
    // SAFETY: live blocks, freed exactly once
    unsafe { heap.dealloc(extra, l) };
    unsafe { heap.dealloc(b1, l) };
    let b2 = heap.alloc(l).expect("alloc after full drain");
    assert_eq!(heap.superpage_count(), 1, "recycle stays bounded");
    // SAFETY: live block
    unsafe { heap.dealloc(b2, l) };
}

#[test]
fn remote_partial_free_keeps_live_blocks_usable() {
    // ADR-0013 regression (defect 1): retirement read the never-
    // maintained meta used_slots, so a remote chain landing on a span
    // with live blocks could retire it mid-use. Chain-free only SOME
    // blocks of a span; the live rest must stay alloc-consistent.
    let mut heap = heap();
    let l = layout(4096, 8);
    let mut blocks = Vec::new();
    for _ in 0..16 {
        blocks.push(heap.alloc(l).expect("alloc"));
    }
    // write a pattern into the blocks kept live
    for (i, b) in blocks.iter().enumerate() {
        // SAFETY: live block
        unsafe { b.as_ptr().write_bytes(i as u8 + 1, 8) };
    }
    // remote-free the first 6 blocks as an address chain (next-pointers
    // written through each block's OWN provenance-carrying pointer)
    let mut chain = usize::MAX;
    for b in blocks.iter().take(6) {
        let addr = b.as_ptr().addr();
        ptr_write_next(b.as_ptr(), chain); // queue exactly once (live block)
        chain = addr;
    }
    // SAFETY: chain holds 6 live blocks queued exactly once
    unsafe { heap.free_remote_chain(chain) };
    // the 10 live blocks still hold their patterns (span NOT retired);
    // fills were i+1 for block index i (i.e. 7..=16 for blocks 6..16)
    for (i, b) in blocks.iter().skip(6).enumerate() {
        // SAFETY: live block, first byte readable
        let got = unsafe { *b.as_ptr() };
        assert_eq!(
            got,
            (i + 6) as u8 + 1,
            "live block {} intact after remote partial free",
            i + 6
        );
    }
    // freeing the remaining 10 locally empties the span -> retire
    for b in blocks.iter().skip(6) {
        // SAFETY: live block, freed exactly once
        unsafe { heap.dealloc(*b, l) };
    }
    // span recycled: same capacity available again, one super-page
    let mut again = Vec::new();
    for _ in 0..16 {
        again.push(heap.alloc(l).expect("alloc from recycled span"));
    }
    assert_eq!(heap.superpage_count(), 1, "span recycled after mixed free");
    for b in again.drain(..) {
        // SAFETY: live block
        unsafe { heap.dealloc(b, l) };
    }
}

/// Write a chain next-pointer into a block's first usize bytes (the
/// remote-free chain convention, `usize::MAX` = end). Takes the
/// provenance-carrying block pointer: writing through an integer
/// address is a strict-provenance violation (miri caught this — the
/// ENGINE re-derives provenance from the registry's `base_ptr` when it
/// walks the chain, but the chain BUILDER must write through its own
/// live pointer).
fn ptr_write_next(block: *mut u8, next: usize) {
    // SAFETY: block is a live 4096-byte allocation owned by the test;
    // its first usize bytes are write-private until the chain is handed
    // to free_remote_chain.
    unsafe { block.cast::<usize>().write_unaligned(next) };
}

#[test]
fn zst_returns_dangling_aligned() {
    let mut heap = heap();
    let z = heap.alloc(layout(0, 16)).expect("ZST");
    assert_eq!(z.as_ptr().addr() % 16, 0, "ZST pointer is aligned");
}

#[test]
fn reserve_directly_uses_base_geometry() {
    // geometry spot-check: BaseAlloc::reserve at 2 MiB align on the
    // aligned backing honors the contract (I5)
    use alloc_core::base::BaseAlloc;
    use core::num::NonZeroUsize;
    let base = StaticBase::wrap(aligned_backing()).expect("wraps");
    let r = base
        .reserve(NonZeroUsize::new(1024).expect("nonzero"), 21)
        .expect("2 MiB-aligned reservation");
    assert_eq!(
        r.start() % (2 * 1024 * 1024),
        0,
        "I5 honored by aligned backing"
    );
}
