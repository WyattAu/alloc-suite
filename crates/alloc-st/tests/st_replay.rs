//! Deterministic replay (the S1.13 property, proven at construction):
//! the same operation sequence on two fresh allocator instances **over
//! the same backing** yields bit-identical addresses — single-threaded
//! LIFO with no randomness. (Across different backing chunks absolute
//! addresses necessarily differ; determinism is relative to identical
//! starting state, which is exactly what replay means.)

// Test ergonomics: expect is the assertion mechanism in tests.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreadable_literal
)]

use core::sync::atomic::AtomicU8;

use alloc_core::base::StaticBase;
use alloc_st::StAlloc;

/// 2 MiB-aligned, zeroed, leaked-for-'static backing (fresh per call).
/// 4 MiB: one 2 MiB super-page plus metadata room (the 2 MiB
/// single-chunk embedded config is S3.12's problem, not the engine's).
fn aligned_backing() -> &'static [AtomicU8] {
    let layout = std::alloc::Layout::from_size_align(4 * 1024 * 1024, 4 * 1024 * 1024)
        .expect("valid Layout");
    // SAFETY: nonzero size; leaked for 'static, never aliased mutably.
    let p = unsafe { std::alloc::alloc_zeroed(layout) };
    assert!(!p.is_null(), "backing allocation");
    // SAFETY: live allocation, zeroed; AtomicU8 layout == u8.
    unsafe { std::slice::from_raw_parts(p.cast::<AtomicU8>(), 4 * 1024 * 1024) }
}

/// A fresh allocator over a given backing (re-initializes metadata on
/// first reserve, so replays start from identical state).
fn heap_over(backing: &'static [AtomicU8]) -> StAlloc<StaticBase> {
    StAlloc::new(StaticBase::wrap(backing).expect("backing wraps"))
}

fn layout(size: usize, align: usize) -> core::alloc::Layout {
    core::alloc::Layout::from_size_align(size, align).expect("valid layout")
}

/// A fixed operation schedule (sizes shuffled by a frozen LCG).
fn schedule() -> Vec<(usize, usize)> {
    let sizes = [16usize, 64, 128, 256, 1024];
    // miri interprets at ~1/100 speed: fewer ops keeps the suite tractable
    // while preserving the property (same ops twice = same addresses).
    let n = if cfg!(miri) { 8 } else { 256 };
    let mut s = 0x5EEDu64;
    let mut out = Vec::new();
    for _ in 0..n {
        s = s
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let idx = ((s >> 33) as usize) % sizes.len();
        out.push((sizes.get(idx).copied().unwrap_or(16), 8));
    }
    out
}

fn run_alloc_only(backing: &'static [AtomicU8], sched: &[(usize, usize)]) -> Vec<usize> {
    let mut heap = heap_over(backing);
    let mut addrs = Vec::new();
    for (size, align) in sched {
        let p = heap.alloc(layout(*size, *align)).expect("alloc");
        addrs.push(p.as_ptr().addr());
    }
    addrs
}

fn run_with_frees(backing: &'static [AtomicU8], sched: &[(usize, usize)]) -> Vec<usize> {
    let mut heap = heap_over(backing);
    let mut live: Vec<(std::ptr::NonNull<u8>, (usize, usize))> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    let mut s = 0x1234u64;
    for (i, (size, align)) in sched.iter().enumerate() {
        let p = heap.alloc(layout(*size, *align)).expect("alloc");
        seen.push(p.as_ptr().addr());
        live.push((p, (*size, *align)));
        // free every third allocation (deterministic pattern)
        s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        if i % 3 == 2 && !live.is_empty() {
            s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            #[allow(clippy::cast_possible_truncation)] // victim < live.len()
            let victim = (s as usize) % live.len();
            let (p, l) = live.remove(victim);
            // SAFETY: live allocation being freed exactly once.
            unsafe { heap.dealloc(p, layout(l.0, l.1)) };
        }
    }
    seen
}

#[test]
fn replay_yields_identical_addresses() {
    let backing = aligned_backing();
    let sched = schedule();
    let a = run_alloc_only(backing, &sched);
    let b = run_alloc_only(backing, &sched);
    assert_eq!(a, b, "same ops on fresh instances = same addresses");
}

#[test]
fn replay_with_frees_yields_identical_addresses() {
    let backing = aligned_backing();
    let sched = schedule();
    let a = run_with_frees(backing, &sched);
    let b = run_with_frees(backing, &sched);
    assert_eq!(a, b, "alloc+free replay = identical addresses");
}
