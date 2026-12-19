//! Allocator-under-test selection (mutually exclusive features).
//!
//! Default: the platform allocator (glibc) — the harness baseline.
//! `global-st`: alloc-st's single-threaded global allocator (run with
//! `--st-only`: its contract is single-threaded).
//! `global-mimalloc`: the mimalloc C allocator (the G1 bar).
//!
//! Precedence under `--all-features` (CI compile gate): `global-st`
//! wins and the mimalloc static is compiled out. Real measurement runs
//! must enable exactly ONE feature explicitly — a run with both is a
//! protocol violation, not a configuration.

#[cfg(feature = "global-st")]
#[global_allocator]
static ST: alloc_st::GlobalStAlloc = alloc_st::GlobalStAlloc;

#[cfg(all(feature = "global-mimalloc", not(feature = "global-st")))]
#[global_allocator]
static MI: mimalloc::MiMalloc = mimalloc::MiMalloc;
