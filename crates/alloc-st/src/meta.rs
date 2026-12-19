//! `MetaVec`: growable arrays for allocator metadata, backed by the base
//! allocator (ADR-0012) — never by the global allocator, which may be
//! this very allocator.
//!
//! Growth reserves fresh base memory and copies; the old region is
//! intentionally leaked (metadata regions are small and bounded by heap
//! growth; returning them is a follow-up). `T: Copy` keeps the copy
//! trivial and the API free of drop handling.
//!
//! The pointer operations below extend ADR-0011's seam inventory (same
//! rules: scoped allows, SAFETY per block, no pointer round-trips).

use core::ptr::NonNull;

use alloc_core::base::BaseAlloc;

use crate::StError;

/// A growable array of `Copy` metadata elements living in base memory.
pub struct MetaVec<T: Copy> {
    ptr: NonNull<T>,
    len: usize,
    cap: usize,
}

impl<T: Copy> MetaVec<T> {
    /// Empty vector; allocates nothing until first push.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ptr: NonNull::dangling(),
            len: 0,
            cap: 0,
        }
    }

    /// Number of live elements.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// True when empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Element `i` if present (no panic).
    #[must_use]
    #[allow(unsafe_code)] // ADR-0011 extension: element read
    pub fn get(&self, i: usize) -> Option<&T> {
        if i < self.len {
            // SAFETY: i < len elements are initialized and alive.
            Some(unsafe { &*self.ptr.as_ptr().add(i) })
        } else {
            None
        }
    }

    /// All live elements.
    #[must_use]
    #[allow(unsafe_code)] // ADR-0011 extension: slice view of live elements
    pub fn as_slice(&self) -> &[T] {
        // SAFETY: ptr..ptr+len are initialized elements; len ≤ cap.
        unsafe { core::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    /// All live elements, mutably.
    #[must_use]
    #[allow(unsafe_code)] // ADR-0011 extension: slice view of live elements
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: as as_slice, with unique access through &mut self.
        unsafe { core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }

    /// Element `i` mutably if present (no panic).
    #[must_use]
    #[allow(unsafe_code)] // ADR-0011 extension: element write
    pub fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        if i < self.len {
            // SAFETY: i < len elements are initialized and alive; &mut self
            // gives unique access.
            Some(unsafe { &mut *self.ptr.as_ptr().add(i) })
        } else {
            None
        }
    }

    /// Iterator over live elements.
    pub fn iter(&self) -> core::slice::Iter<'_, T> {
        self.as_slice().iter()
    }

    /// Mutable iterator over live elements.
    pub fn iter_mut(&mut self) -> core::slice::IterMut<'_, T> {
        self.as_mut_slice().iter_mut()
    }

    /// Append `v`, reserving from `base` when full.
    ///
    /// # Errors
    /// [`StError::Oom`] when the base cannot reserve or the size
    /// arithmetic overflows.
    #[allow(unsafe_code)] // ADR-0011 extension: element write
    pub fn push<B: BaseAlloc>(&mut self, base: &B, v: T) -> Result<(), StError> {
        if self.len == self.cap {
            self.grow(base)?;
        }
        // SAFETY: len < cap after grow; slot len is uninitialized space
        // inside the reserved region.
        unsafe { self.ptr.as_ptr().add(self.len).write(v) };
        self.len += 1;
        Ok(())
    }

    /// Remove and return the last element.
    #[allow(unsafe_code)] // ADR-0011 extension: element read
    pub fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        // SAFETY: index len was initialized; reading it once and shrinking
        // len means it is never read again (T: Copy, no drop).
        Some(unsafe { self.ptr.as_ptr().add(self.len).read() })
    }

    /// Remove element `i` by swapping in the last; `None` if absent.
    ///
    /// Found by miri (`st_basic::large_objects`): when `i` is the last
    /// element, `copy_nonoverlapping(src, src, 1)` is UB by contract even
    /// though it is a hardware no-op — the tail move is skipped in that
    /// case.
    #[allow(unsafe_code)] // ADR-0011 extension: element move
    pub fn swap_remove(&mut self, i: usize) -> Option<T> {
        if i >= self.len {
            return None;
        }
        let last = self.len - 1;
        // SAFETY: both indices < len; the tail move is skipped when the
        // victim is the tail itself (identical ranges are UB for
        // copy_nonoverlapping); all slots stay initialized (T: Copy).
        unsafe {
            let p = self.ptr.as_ptr();
            let victim = p.add(i).read();
            if i != last {
                core::ptr::copy_nonoverlapping(p.add(last), p.add(i), 1);
            }
            self.len = last;
            Some(victim)
        }
    }

    /// First index matching `f`.
    pub fn position(&self, f: impl FnMut(&T) -> bool) -> Option<usize> {
        self.as_slice().iter().position(f)
    }

    /// Last index matching `f`.
    pub fn rposition(&self, f: impl FnMut(&T) -> bool) -> Option<usize> {
        self.as_slice().iter().rposition(f)
    }

    /// Double the capacity through `base`; old region leaks (ADR-0012).
    #[allow(unsafe_code)] // ADR-0011 extension: region copy
    fn grow<B: BaseAlloc>(&mut self, base: &B) -> Result<(), StError> {
        let new_cap = if self.cap == 0 {
            4
        } else {
            self.cap.saturating_mul(2)
        };
        let bytes = new_cap
            .checked_mul(core::mem::size_of::<T>())
            .ok_or(StError::Oom)?;
        let align_log2 = core::mem::align_of::<T>().trailing_zeros();
        let region = base
            .reserve(
                core::num::NonZeroUsize::new(bytes).ok_or(StError::Oom)?,
                align_log2,
            )
            .map_err(|_| StError::Oom)?;
        let new_ptr = region.base_ptr().cast::<T>();
        // SAFETY: new region holds at least len elements (bytes ≥
        // len * size_of::<T>()); old and new regions are disjoint;
        // old elements are Copy. Count 0 skips: even an empty copy must
        // not see dangling pointers (ub_checks precondition).
        if self.len > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(self.ptr.as_ptr(), new_ptr.as_ptr(), self.len);
            }
        }
        self.ptr = new_ptr;
        self.cap = new_cap;
        Ok(())
    }
}

impl<T: Copy + core::fmt::Debug> core::fmt::Debug for MetaVec<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

// SAFETY: MetaVec's elements are Copy (no drop), all access is
// bounds-checked through &self/&mut self, and the MT front-end
// serializes writers per heap (single-owner contract, ADR-0012). The
// NonNull field is provenance for the reserved region only.
#[allow(unsafe_code)] // ADR-0012: container Send/Sync contract
unsafe impl<T: Copy + Send> Send for MetaVec<T> {}
#[allow(unsafe_code)] // ADR-0012 family
unsafe impl<T: Copy + Sync> Sync for MetaVec<T> {}

impl<T: Copy> Default for MetaVec<T> {
    fn default() -> Self {
        Self::new()
    }
}
