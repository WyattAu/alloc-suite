//! # alloc-bench
//!
//! Pre-registered allocator benchmark harness for the alloc-suite gates
//! (roadmap §2, sprint 1.01). Design constraints, each traceable to a
//! documented failure mode in the allocator-benchmarking literature:
//!
//! - **Fixed-op-budget steady-state** loops, not adaptive sampling:
//!   criterion's per-iteration model mis-measures multithreaded work
//!   (thread setup inside the timed closure dominates). Every workload
//!   executes a fixed op count per timed round.
//! - **Min-of-N interleaved** rounds: rounds interleave workloads so
//!   thermal/clock drift cannot order the results; the minimum is the
//!   robust estimator for allocator throughput (jitter only ever slows
//!   you down).
//! - **Seeded deterministic scheduling**: a frozen `SplitMix64` stream
//!   (the chaos-kit pattern) so every run applies the same alloc/free
//!   schedule given the same seed — reproducibility is a gate, not a hope.
//! - **Safe cross-thread frees**: handoff uses `Box<[u8]>` over channels,
//!   so the receiving thread performs the deallocation with zero
//!   `unsafe`. Channel cost is included in the measurement; since every
//!   allocator is measured through the same harness, comparisons stay fair.
//! - **bench-hub emission**: results are written in the iai text form
//!   (`bench metric value`), which bench-hub ingests into estate.data
//!   records for noise-floored, nonzero-exit regression comparison.

pub mod report;
pub mod rng;
pub mod runner;
pub mod workloads;

// `not(test)`: cargo test runs tests as parallel in-process threads;
// installing a single-threaded global allocator (REQ-ST-005) there
// corrupts the engine registry and fires the K7 coherence oracle
// (observed 2026-12-19). The allocators are for bench RUNS, which set
// --test-threads/--st-only explicitly.
#[cfg(all(any(feature = "global-st", feature = "global-mimalloc"), not(test)))]
mod global;

pub use runner::{SuiteResult, WorkloadResult};
pub use workloads::{Status, Workload, SUITE};
