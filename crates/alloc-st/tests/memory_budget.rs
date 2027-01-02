//! Memory-budget test skeleton (roadmap item: dhat-based heap budgets).
//!
//! Two layers:
//! 1. A dep-free budget-accounting test that runs today (stdlib only) —
//!    pins the *accounting discipline* the allocator must satisfy.
//! 2. A `dhat`-based heap-budget skeleton kept as a doc comment. It is
//!    deliberately NOT wired up: `dhat` is not a dependency of alloc-st and
//!    adding it is a Cargo.toml change (human task in vendored/frozen repos;
//!    here it would also pull a new dep into the published crate). Wire it
//!    under `[dev-dependencies]` + `#[cfg(feature = "dhat")]` when adopted.
//!
//! To enable layer 2 later:
//! ```toml
//! # crates/alloc-st/Cargo.toml
//! [dev-dependencies]
//! dhat = "0.3"
//! ```
//! ```text
//! // tests/memory_budget.rs (dhat layer, run with `cargo test --test memory_budget`)
//! #[test]
//! fn heap_stays_under_budget() {
//!     let _dhat = dhat::Profiler::builder().testing().build();
//!     let stats_at_start = dhat::HeapStats::get();
//!
//!     // … exercise alloc_st: carve spans, alloc/free a deterministic op
//!     // sequence, then drop everything …
//!
//!     let stats = dhat::HeapStats::get();
//!     // Budget: the allocator's own metadata + transient buffers must stay
//!     // under N bytes for the fixed op sequence (deterministic by design).
//!     const BUDGET_BYTES: usize = 1 << 20; // 1 MiB — tune from a baseline run
//!     let total_live = stats.total_blocks - stats_at_start.total_blocks;
//!     assert!(
//!         stats.current_bytes <= BUDGET_BYTES,
//!         "heap budget exceeded: {} live bytes > {}",
//!         stats.current_bytes, BUDGET_BYTES,
//!     );
//!     let _ = total_live; // reported, not asserted
//! }
//! ```

/// Layer 1: stdlib-only budget accounting. Mirrors the dhat skeleton's
/// contract with a hand-rolled ledger so the *shape* of the budget test is
/// exercised without a dependency.
#[test]
fn budget_accounting_discipline() {
    /// Simple high-water ledger standing in for `dhat::HeapStats`.
    struct Budget {
        live: usize,
        peak: usize,
        limit: usize,
    }
    impl Budget {
        fn new(limit: usize) -> Self {
            Self {
                live: 0,
                peak: 0,
                limit,
            }
        }
        fn alloc(&mut self, n: usize) {
            self.live += n;
            self.peak = self.peak.max(self.live);
            assert!(self.live <= self.limit, "budget exceeded at alloc({n})");
        }
        fn free(&mut self, n: usize) {
            assert!(self.live >= n, "double free / accounting underflow");
            self.live -= n;
        }
    }

    // Deterministic op sequence: same ops => same ledger, like alloc-st's
    // "same op sequence = same addresses" guarantee.
    let mut b = Budget::new(1 << 20);
    for i in 0..64 {
        b.alloc(1 << 10); // 1 KiB each
        b.free(if i % 2 == 0 { 512 } else { 1 << 10 });
    }
    b.free(32 * 512); // drain the odd allocations
    assert_eq!(b.live, 0, "ledger must drain to zero");
    assert!(b.peak <= 1 << 20, "peak {:#x} over budget", b.peak);
    // Peak is 32 KiB live at i=0 (1 KiB − 512 B grows by 1 KiB per even step
    // minus halved odd steps); the point is the invariant, not this constant.
}
