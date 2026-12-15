//! Size-class table (provisional geometry; ADR-0002 finalizes).
//!
//! Alignment rule: a class of size `s` serves alignments up to
//! `s & s.wrapping_neg()` — the largest power of two dividing `s` —
//! because slots carved at `span_base + k*s` inherit `gcd(s, span_align)`
//! and `span_align` (64 KiB) is an upper bound on every class's pow2
//! divisor. That identity is invariant I8 (tests/geometry.rs) and is the
//! Lean-provable kernel for S1.09.
//!
//! Table indexing below uses direct indexing with a proven bound
//! (`idx < CLASS_COUNT == CLASSES.len()`), the estate-sanctioned
//! targeted exception to `indexing_slicing`: the bound is structural,
//! and the functions must stay `const` (`slice::get` is not const).

/// The table: 32 classes, 8 B..4 KiB, growing 8 B → 512 B steps.
pub const CLASSES: &[usize] = &[
    8, 16, 24, 32, 40, 48, 56, 64, // 8 B steps
    80, 96, 112, 128, // 16 B steps
    160, 192, 224, 256, // 32 B steps
    320, 384, 448, 512, // 64 B steps
    640, 768, 896, 1024, // 128 B steps
    1280, 1536, 1792, 2048, // 256 B steps
    2560, 3072, 3584, 4096, // 512 B steps
];

/// Largest size served by a class; above this = large-object path.
pub const MAX_SMALL: usize = 4096;

/// Minimum alignment the base scheme serves (smallest class's pow2 divisor).
pub const MIN_ALIGN: usize = 8;

/// Number of classes. Const so tables can be indexed statically.
pub const CLASS_COUNT: usize = CLASSES.len();

/// Largest power of two dividing `s` (lowest set bit). For `s == 0`
/// returns 0 — callers never pass 0 (classes are ≥ 8).
#[must_use]
pub const fn pow2_divisor(s: usize) -> usize {
    s & s.wrapping_neg()
}

/// Alignment served by class index `idx`. Total: out-of-range yields 0
/// ("serves nothing").
#[must_use]
pub const fn class_align(idx: usize) -> usize {
    if idx < CLASS_COUNT {
        // proven bound: idx < len
        #[allow(clippy::indexing_slicing)]
        {
            pow2_divisor(CLASSES[idx])
        }
    } else {
        0
    }
}

/// Class size for index `idx`. Total: out-of-range yields 0.
#[must_use]
pub const fn class_size(idx: usize) -> usize {
    if idx < CLASS_COUNT {
        // proven bound: idx < len
        #[allow(clippy::indexing_slicing)]
        {
            CLASSES[idx]
        }
    } else {
        0
    }
}

/// Smallest class index serving `size` bytes with `align` alignment.
/// Total function; `None` means "not a small allocation" (dedicated/large
/// path upstream). `align` is normalized to its pow2 ceiling first, so
/// non-pow2 aligns behave like the next pow2 up.
#[must_use]
pub const fn class_for(size: usize, align: usize) -> Option<usize> {
    if size > MAX_SMALL || align > MAX_SMALL || align == 0 {
        return None;
    }
    let need = align.next_power_of_two();
    let mut i = 0;
    while i < CLASS_COUNT {
        // proven bound: i < len
        #[allow(clippy::indexing_slicing)]
        let s = CLASSES[i];
        if s >= size && pow2_divisor(s) >= need {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Waste of serving `size` with class index `idx`. Total: 0 when the
/// class is out of range or undersized.
#[must_use]
pub const fn waste(size: usize, idx: usize) -> usize {
    if idx < CLASS_COUNT {
        // proven bound: idx < len
        #[allow(clippy::indexing_slicing)]
        let s = CLASSES[idx];
        s.saturating_sub(size)
    } else {
        0
    }
}

/// Monotonicity check used by tests and later by Lean (I1).
#[must_use]
pub const fn table_is_strictly_increasing() -> bool {
    let mut i = 1;
    while i < CLASS_COUNT {
        // proven bound: i and i-1 < len
        #[allow(clippy::indexing_slicing)]
        {
            if CLASSES[i] <= CLASSES[i - 1] {
                return false;
            }
        }
        i += 1;
    }
    true
}
