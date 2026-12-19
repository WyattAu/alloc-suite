//! Unix mmap/munmap backing — the audited OS seam (ADR-0007).
//!
//! The `unsafe` budget is exactly two wrapper functions (`sys_reserve`,
//! `sys_trim`) plus the trait's `unsafe fn release` implementation.
//! Every block carries its `// SAFETY:` argument. Arithmetic is checked
//! *before* any call; failure paths escape as `BaseError`, never as
//! partial state.

use core::num::NonZeroUsize;
use core::ptr::NonNull;

use super::{BaseAlloc, BaseError, Region};

/// Zero-initialized, lazily-paged reservations. `Sync` (stateless).
#[derive(Debug, Clone, Copy, Default)]
pub struct MmapBase;

/// Page size for trim granularity (4 KiB standard; 16 KiB arm64-apple is
/// out of scope for this backend — cfg(unix)-linux family focus).
const PAGE: usize = 4096;

/// Max alignment this backend serves via the over-reserve/trim scheme.
/// Beyond this, callers belong at the huge-page layer (S3.01).
const MAX_ALIGN_LOG2: u32 = 25; // 32 MiB

impl MmapBase {
    /// SAFETY-contract-free math: where the live region sits inside the
    /// kernel mapping. Returns `(start, head_len, tail_start, tail_len)`
    /// — all four inside `[r0, r0 + over_page)`, trims page-aligned.
    /// Plain `Option` returns (no `?`) — const fn keeps `?` unstable.
    /// `pub(crate)`: visible to the kani harness (verify.rs, K5) without
    /// leaving the crate.
    #[must_use]
    pub(crate) const fn placement(
        r0: usize,
        over_page: usize,
        bytes: usize,
        align: usize,
    ) -> Option<(usize, usize, usize, usize)> {
        let Some(start) = r0.checked_next_multiple_of(align) else {
            return None;
        };
        let Some(head) = start.checked_sub(r0) else {
            return None;
        };
        let Some(t) = start.checked_add(bytes) else {
            return None;
        };
        // checked: total function (I9) — near-MAX addresses yield None
        // instead of a panic; reserve()'s error path covers the None
        let Some(tail_start) = t.checked_next_multiple_of(PAGE) else {
            return None;
        };
        let Some(map_end) = r0.checked_add(over_page) else {
            return None;
        };
        if tail_start > map_end {
            return None;
        }
        let Some(tail_len) = map_end.checked_sub(tail_start) else {
            return None;
        };
        Some((start, head, tail_start, tail_len))
    }

    /// The audited reservation call. `len` > 0, page-multiple.
    #[allow(unsafe_code)] // ADR-0007 seam 1/2: mmap(2)
    fn sys_reserve(len: NonZeroUsize) -> Result<Region, BaseError> {
        let rc = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                len.get(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if rc == libc::MAP_FAILED {
            return Err(BaseError::OutOfMemory);
        }
        // SAFETY: `rc` is a valid mapping of exactly `len.get()` bytes per
        // mmap(2) on success; NonNull carries the mapping's provenance so
        // every derived access is miri-valid (ADR-0007 discipline).
        match NonNull::new(rc.cast::<u8>()) {
            Some(nn) => Region::from_ptr(nn, len).ok_or(BaseError::Overflow),
            None => Err(BaseError::OutOfMemory),
        }
    }

    /// The audited release call. `head` may be 0 (no-op skipped).
    /// `base_ptr` carries the mapping's provenance.
    #[allow(unsafe_code)] // ADR-0007 seam 2/2: munmap(2)
    fn sys_trim(base_ptr: *mut u8, len: usize) {
        if len == 0 {
            return;
        }
        // SAFETY: [base, base+len) lies strictly inside the mapping
        // returned by sys_reserve (placement() computed the head/tail
        // within the reserved region), and base+len is page-aligned by
        // construction (PAGE-multiple over-reserve). munmap(2) permits
        // any page-aligned sub-range of a mapping; the pointer carries
        // the mapping's own provenance via with_addr from the mmap ptr.
        let rc = unsafe { libc::munmap(base_ptr.cast::<core::ffi::c_void>(), len) };
        debug_assert_eq!(rc, 0, "munmap of a mapped sub-range must succeed");
        let _ = rc; // release build: kernel errors here are contract bugs
    }
}

impl BaseAlloc for MmapBase {
    fn reserve(&self, bytes: NonZeroUsize, align_log2: u32) -> Result<Region, BaseError> {
        if align_log2 > MAX_ALIGN_LOG2 {
            return Err(BaseError::Unsupported);
        }
        let align = 1_usize
            .checked_shl(align_log2.min(31))
            .ok_or(BaseError::Overflow)?;
        let align = align.max(PAGE);
        // over-reserve: bytes + align headroom guarantees an aligned
        // start inside the mapping; both trims are page-aligned.
        let over = bytes.get().checked_add(align).ok_or(BaseError::Overflow)?;
        let over_page = over
            .checked_next_multiple_of(PAGE)
            .ok_or(BaseError::Overflow)?;
        let over_len = NonZeroUsize::new(over_page).ok_or(BaseError::Overflow)?;

        let reserved = Self::sys_reserve(over_len)?;
        let Some((start, head, tail_start, tail_len)) =
            Self::placement(reserved.start(), over_page, bytes.get(), align)
        else {
            Self::sys_trim(reserved.base_ptr().as_ptr(), over_page);
            return Err(BaseError::Overflow);
        };
        let map_ptr = reserved.base_ptr().as_ptr();
        Self::sys_trim(map_ptr, head);
        Self::sys_trim(map_ptr.with_addr(tail_start), tail_len);
        // proven bound: start+bytes ≤ tail_start ≤ reserved.end();
        // provenance derived from the mapping pointer (never Region::new)
        NonNull::new(map_ptr.with_addr(start))
            .and_then(|nn| Region::from_ptr(nn, bytes))
            .ok_or(BaseError::Overflow)
    }

    #[allow(unsafe_code)] // ADR-0007: trait contract, delegates to seam 2/2
    unsafe fn release(&self, region: Region) {
        // SAFETY: region came from self.reserve (trait contract), is
        // live, and is released exactly once. The live mapping extent
        // after reserve()'s trims is round_up(bytes, PAGE) — exactly
        // what we unmap; no adjacent reservation is touched. The pointer
        // carries the mapping's provenance.
        let Some(len) = region.bytes().checked_next_multiple_of(PAGE) else {
            return;
        };
        Self::sys_trim(region.base_ptr().as_ptr(), len);
    }
}
