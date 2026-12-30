//! Deterministic instruction-count budgets for the engine's hot paths
//! (ADR-0022; survey III #23). Instructions don't vary with co-tenant
//! load, so this gate works during build storms — unlike ns/op.
//!
//! Each benchmark counts ONE engine operation from a warm, primed span.
//! Budgets live in docs/IAI-BUDGETS.md; iai-callgrind fails >5% vs the
//! parent baseline by default.
//!
//! STATUS (2026-12-28): compiles; the runner discovery is a scoped
//! follow-up — libtest reports "running 0 tests" under the callgrind
//! runner, so the #[library_benchmark] expansion isn't producing test
//! fns (likely an iai-callgrind 0.14 API detail; check the docs vs our
//! `#[bench::warm(engine())]` setup form). The ns/op suite continues to
//! gate until this lands.

use iai_callgrind::{client_requests, library_benchmark, library_benchmark_group, main};

use alloc_core::base::StaticBase;
use alloc_st::StAlloc;
use std::hint::black_box;
use std::sync::atomic::AtomicU8;

fn layout16() -> core::alloc::Layout {
    core::alloc::Layout::from_size_align(16, 8).expect("valid layout")
}

fn backing() -> &'static [AtomicU8] {
    let layout = std::alloc::Layout::from_size_align(4 * 1024 * 1024, 2 * 1024 * 1024)
        .expect("valid layout");
    // SAFETY: nonzero size; leaked for 'static (bench fixture).
    let p = unsafe { std::alloc::alloc_zeroed(layout) };
    assert!(!p.is_null(), "backing allocation");
    // SAFETY: live allocation of exactly this extent.
    unsafe { std::slice::from_raw_parts(p.cast::<AtomicU8>(), 4 * 1024 * 1024) }
}

fn engine() -> &'static mut StAlloc<StaticBase> {
    let heap = Box::leak(Box::new(StAlloc::new(
        StaticBase::wrap(backing()).expect("wrap"),
    )));
    // prime one span: carve + alloc/free cycle so the freelist is warm
    let warm: Vec<_> = (0..64)
        .filter_map(|_| heap.alloc(black_box(layout16())).ok())
        .collect();
    for p in &warm {
        // SAFETY: live block freed exactly once.
        unsafe { heap.dealloc(*p, layout16()) };
    }
    heap
}

// One 16-B alloc from the warm freelist (iai counts its instructions;
// the budget lives in docs/IAI-BUDGETS.md).
#[library_benchmark]
#[bench::warm(engine())]
fn bench_alloc16(heap: &mut StAlloc<StaticBase>) -> std::ptr::NonNull<u8> {
    heap.alloc(layout16()).expect("alloc")
}

// One 16-B alloc+free round trip.
#[library_benchmark]
#[bench::warm(engine())]
fn bench_alloc_free16(heap: &mut StAlloc<StaticBase>) {
    let p = heap.alloc(layout16()).expect("alloc");
    // SAFETY: live block freed exactly once.
    unsafe { heap.dealloc(p, layout16()) };
}

library_benchmark_group!(name = engine_hot_paths; benchmarks = bench_alloc16, bench_alloc_free16);
main!(library_benchmark_groups = engine_hot_paths);
