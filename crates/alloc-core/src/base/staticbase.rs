//! Static backing (feature `base-static`): wrap a `&'static [AtomicU8]`.
//!
//! 100% safe — addresses come from `.addr()` on shared references, the
//! release contract is enforced by `Cell` semantics (static backing is
//! never released), and the single-claim rule is a `Cell<bool>`.
//! Carving this chunk into spans is the allocator core's job (alloc-st,
//! S1.09), not the base's — same split as ferroc's `base-static`.

use core::sync::atomic::AtomicU8;
use core::num::NonZeroUsize;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, Ordering};

use super::{BaseAlloc, BaseError, Region};

/// Static memory backing. Construct from a `&'static [AtomicU8]` (a
/// `static` array, a leaked box, or any forever-shared buffer).
/// `AtomicU8` rather than `Cell`: the base must be `Sync` (trait bound),
/// atomics are const-constructible to zero, and the base itself never
/// touches bytes — the type is provenance + sharing, nothing more.
#[derive(Debug)]
pub struct StaticBase {
    chunk: Region,
    claimed: AtomicBool,
}

// SAFETY: the region's pointer is derived from `&'static [AtomicU8]` —
// shared forever, never mutated through it by the base itself; sharing
// StaticBase across threads is therefore sound.
#[allow(unsafe_code)] // ADR-0007: the Sync impl is the sharing contract
unsafe impl Sync for StaticBase {}

impl StaticBase {
    /// Wrap a forever-shared byte buffer. `None` when the slice is empty
    /// or its address range overflows (never in practice).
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
            claimed: AtomicBool::new(false),
        })
    }

    /// The backing range (for the allocator core to carve).
    #[must_use]
    pub const fn chunk(&self) -> Region {
        self.chunk
    }
}

impl BaseAlloc for StaticBase {
    /// Claims the whole chunk (v0 semantics: one claim, then exhausted).
    /// `align_log2` is **advisory** in v0: the chunk start is whatever
    /// the static is, and alignment *within* the chunk is the carver's
    /// concern (alloc-st, S1.09) — a whole-chunk claim cannot demand
    /// chunk-start alignment it does not control.
    ///
    /// # Errors
    /// - [`BaseError::OutOfMemory`]: already claimed, or `bytes` exceeds
    ///   the chunk
    /// - [`BaseError::Overflow`]: `align_log2` ≥ usize bits
    fn reserve(&self, bytes: NonZeroUsize, align_log2: u32) -> Result<Region, BaseError> {
        // single claim: the whole chunk or nothing; carving is upstream.
        // Size fit is checked first so over-requests report
        // OutOfMemory (the caller-actionable error).
        if self
            .claimed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(BaseError::OutOfMemory);
        }
        if bytes.get() > self.chunk.bytes() {
            self.claimed.store(false, Ordering::Release);
            return Err(BaseError::OutOfMemory);
        }
        if align_log2 >= usize::BITS {
            return Err(BaseError::Overflow);
        }
        // align_log2 is advisory in v0 (see doc above)
        Ok(self.chunk)
    }

    /// Contract violation for static backing: static memory is never
    /// returned. Traps in debug; tolerated in release only because the
    /// trait signature forces an implementation.
    #[allow(unsafe_code)] // ADR-0007 budget: trait impl, body stays safe
    unsafe fn release(&self, _region: Region) {
        debug_assert!(false, "StaticBase: release is a contract violation");
    }
}
