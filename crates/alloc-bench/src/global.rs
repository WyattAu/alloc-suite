//! Allocator-under-test selection (mutually exclusive features).
//!
//! Default: the platform allocator (glibc) — the harness baseline.
//! `global-st`: alloc-st's single-threaded global allocator (run with
//! `--st-only`: its contract is single-threaded).
//! `global-mimalloc`: the mimalloc C allocator (the G1 bar).

#[cfg(feature = "global-st")]
#[global_allocator]
static ST: alloc_st::GlobalStAlloc = alloc_st::GlobalStAlloc;

#[cfg(feature = "global-mimalloc")]
#[global_allocator]
static MI: mimalloc::MiMalloc = mimalloc::MiMalloc;
