//! The base-allocator seam: region handles, the [`BaseAlloc`] trait, and
//! backends (ADR-0007).
//!
//! [`Region`] is an address-range *handle* — it never dereferences.
//! The math backend ([`StaticBase`]) is 100% safe; the OS backend
//! ([`MmapBase`], feature `base-mmap`, cfg(unix)) carries the suite's
//! only audited `unsafe`, scoped and counted per ADR-0007.

use core::num::NonZeroUsize;

pub mod staticbase;
#[cfg(unix)]
pub mod mmap;

pub use staticbase::StaticBase;
#[cfg(unix)]
pub use mmap::MmapBase;

/// A reserved address range: `[start, start + bytes)`. A handle, not a
/// reference — converting `start` to a pointer is the caller's audited
/// decision (and only after the backing allocator says the range is live).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    start: usize,
    bytes: NonZeroUsize,
}

impl Region {
    /// Total constructor: `None` when `bytes == 0` or `start + bytes`
    /// overflows.
    #[must_use]
    pub const fn new(start: usize, bytes: NonZeroUsize) -> Option<Self> {
        let b = bytes.get();
        if start.checked_add(b).is_some() {
            Some(Self { start, bytes })
        } else {
            None
        }
    }

    /// First address of the range.
    #[must_use]
    pub const fn start(&self) -> usize {
        self.start
    }

    /// Length in bytes (never zero by construction).
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.bytes.get()
    }

    /// One past the last address (cannot overflow: construction checked).
    #[must_use]
    pub const fn end(&self) -> usize {
        self.start + self.bytes.get()
    }

    /// Containment test.
    #[must_use]
    pub const fn contains(&self, addr: usize) -> bool {
        addr >= self.start && addr < self.end()
    }
}

/// Base-allocation failure modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseError {
    /// The OS/base refused the reservation (ENOMEM-class).
    OutOfMemory,
    /// Alignment or size arithmetic overflowed before any call was made.
    Overflow,
    /// The backend does not implement this operation.
    Unsupported,
}

/// A reservation backend: produces zero-initialized address ranges and
/// releases them. Implementations are `Sync` — backends are shared.
///
/// # Safety contract of [`BaseAlloc::release`]
/// A [`Region`] must be released at most once, only to the backend that
/// reserved it, and never used after release. Implementations assert the
/// cheap parts in debug builds; full tracking is alloc-st's job (S1.09).
// The `unsafe fn` declarations below are part of the ADR-0007 budget
// (trait-contract pattern); bodies stay safe unless documented.
#[allow(unsafe_code)]
pub trait BaseAlloc: Sync {
    /// Reserve `bytes` bytes with alignment `2^align_log2`. The returned
    /// memory is zero-initialized (I10) and lazily paged where the base
    /// supports it.
    ///
    /// Total in the error case: no partial regions escape.
    ///
    /// # Errors
    /// - [`BaseError::OutOfMemory`]: the base refused the reservation
    ///   (or it was already claimed, for single-claim backends)
    /// - [`BaseError::Overflow`]: arithmetic would overflow, or the
    ///   base cannot meet the alignment
    /// - [`BaseError::Unsupported`]: beyond the backend's budget
    fn reserve(&self, bytes: NonZeroUsize, align_log2: u32) -> Result<Region, BaseError>;

    /// Release a region previously reserved from `self`.
    ///
    /// # Safety
    /// `region` must have been returned by `self.reserve`, must not have
    /// been released before, and no live allocation may sit inside it.
    unsafe fn release(&self, region: Region);

    /// Decommit `len` bytes at `offset` inside a region (advice to the
    /// OS: reclaim the pages, keep the range). Optional capability.
    ///
    /// # Safety
    /// `[offset, offset+len)` must lie inside `region`, and the bytes
    /// must not be in use (their contents are lost; re-touching yields
    /// fresh zero pages where supported).
    ///
    /// # Errors
    /// - [`BaseError::Unsupported`]: backend has no decommit (v0 default)
    /// - [`BaseError::OutOfMemory`]: OS advice call failed
    #[allow(unsafe_code)] // ADR-0007 budget: default no-op, no unsafe ops
    unsafe fn decommit(&self, _region: Region, _offset: usize, _len: NonZeroUsize) -> Result<(), BaseError> {
        Err(BaseError::Unsupported)
    }
}
