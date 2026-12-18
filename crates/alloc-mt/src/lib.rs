//! # alloc-mt
//!
//! Multithreaded allocator for the alloc-suite (roadmap S2, built under
//! ADR-0000: no performance claims until G2).
//!
//! Layering:
//! - each thread owns a private heap (alloc-st engine, S1.09);
//! - frees of foreign blocks go to the owner through **remote-free
//!   queues** (this module) — the concurrency primitive proven here
//!   before it ever carries real blocks;
//! - the owner drains its queues at safe points and returns blocks to
//!   its spans.
//!
//! The remote-free design duel (roadmap S2.03) compares the
//! owner-queue (Treiber-style intrusive list, drain-swap) against a
//! message-queue (bounded ring) head-to-head. Both live here, both
//! loom-verified, before any benchmark decides.

#![deny(unsafe_code)]

pub mod heap;
pub mod remote;

pub use heap::Registry;

#[cfg(feature = "loom")]
pub(crate) mod sync {
    pub use loom::sync::atomic::{AtomicUsize, Ordering};
}

#[cfg(not(feature = "loom"))]
pub(crate) mod sync {
    pub use core::sync::atomic::{AtomicUsize, Ordering};
}
