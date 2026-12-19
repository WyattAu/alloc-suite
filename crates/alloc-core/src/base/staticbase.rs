//! Static backing (feature `base-static`): a bump allocator over a
//! `&'static [AtomicU8]`.
//!
//! 100% safe in its own logic (the region pointer comes from a shared
//! reference, the cursor is an `AtomicUsize`), multi-claim by design:
//! the allocator core reserves span-sized regions AND its metadata from
//! the same chunk, so a single-claim base is unusable (found when
//! `MetaVec` growth competed with the first super-page, ADR-0012).
//! Release is a no-op: static memory is never returned.

use core::num::NonZeroUsize;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use super::{BaseAlloc, BaseError, Region};

/// Static memory backing. Construct from a `&'static [AtomicU8]` (a
/// `static` array, a leaked box, or any forever-shared buffer).
#[derive(Debug)]
pub struct StaticBase {
    chunk: Region,
    /// Bump cursor, bytes used from `chunk.start()`.
    cursor: AtomicUsize,
    claimed: AtomicBool,
}

// SAFETY: the region's pointer is derived from `&'static [AtomicU8]` —
// shared forever, never mutated through it by the base itself; the
// cursor is atomic. Sharing StaticBase across threads is sound.
#[allow(unsafe_code)] // ADR-0007: the Sync impl is the sharing contract
unsafe impl Sync for StaticBase {}

impl StaticBase {
    /// Wrap a forever-shared byte buffer. `None` when empty or when the
    /// address range overflows.
    #[must_use]
    pub fn wrap(buf: &'static [AtomicU8]) -> Option<Self> {
        if buf.is_empty() {
            return None;
        }
        Region::from_ptr(
            NonNull::from(buf).cast::<u8>(),
            NonZeroUsize::new(buf.len())?,
        )
        .map(|chunk| Self {
            chunk,
            cursor: AtomicUsize::new(0),
            claimed: AtomicBool::new(false),
        })
    }

    /// The backing range (diagnostics / tests).
    #[must_use]
    pub const fn chunk(&self) -> Region {
        self.chunk
    }
}

impl BaseAlloc for StaticBase {
    /// Bump-allocates `bytes` aligned to `2^align_log2` from the chunk.
    ///
    /// # Errors
    /// - [`BaseError::OutOfMemory`]: chunk exhausted
    /// - [`BaseError::Overflow`]: alignment or size arithmetic overflows
    fn reserve(&self, bytes: NonZeroUsize, align_log2: u32) -> Result<Region, BaseError> {
        if align_log2 >= usize::BITS {
            return Err(BaseError::Overflow);
        }
        let align = 1usize << align_log2;
        let mut cur = self.cursor.load(Ordering::Acquire);
        loop {
            // align the ABSOLUTE address, then express it relative to the
            // chunk (the chunk itself is not necessarily aligned)
            let abs = self
                .chunk
                .start()
                .checked_add(cur)
                .ok_or(BaseError::Overflow)?
                .checked_add(align - 1)
                .ok_or(BaseError::Overflow)?
                & !(align - 1);
            let rel = abs
                .checked_sub(self.chunk.start())
                .ok_or(BaseError::Overflow)?;
            let end = rel.checked_add(bytes.get()).ok_or(BaseError::Overflow)?;
            if end > self.chunk.bytes() {
                return Err(BaseError::OutOfMemory);
            }
            match self
                .cursor
                .compare_exchange_weak(cur, end, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    let start = self
                        .chunk
                        .start()
                        .checked_add(rel)
                        .ok_or(BaseError::Overflow)?;
                    self.claimed.store(true, Ordering::Release);
                    // provenance from the chunk's own pointer
                    let ptr = self.chunk.base_ptr().as_ptr().with_addr(start);
                    return NonNull::new(ptr)
                        .and_then(|nn| Region::from_ptr(nn, bytes))
                        .ok_or(BaseError::Overflow);
                }
                Err(now) => cur = now,
            }
        }
    }

    /// No-op: static memory is never returned (the trait contract's
    /// conservative case; debug builds note misuse via the cursor).
    #[allow(unsafe_code)] // ADR-0007 budget: trait impl, body stays safe
    unsafe fn release(&self, _region: Region) {
        // intentionally empty: the chunk outlives the process
    }
}
