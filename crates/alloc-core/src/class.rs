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
///
/// O(1) resolution: classes are grouped by exact byte-stride bands
/// (step `8·2^k`); the band follows from the size's bit length, and a
/// per-band offset + residual division pick the index without a scan.
/// The forward alignment walk is bounded (≤ 4 entries per band, ≤ 6
/// bands). Kani K1 proves this form equivalent to the linear scan.
#[must_use]
pub const fn class_for(size: usize, align: usize) -> Option<usize> {
    const BAND_OFFSET: [usize; 7] = [0, 8, 12, 16, 20, 24, 28];
    const BAND_FLOOR: [usize; 7] = [0, 64, 128, 256, 512, 1024, 2048];
    const BAND_STEP: [usize; 7] = [8, 16, 32, 64, 128, 256, 512];

    if size > MAX_SMALL || align > MAX_SMALL || align == 0 {
        return None;
    }
    let need = align.next_power_of_two();

    // Band k holds classes with step 8·2^k. A size in band k, below the
    // band's ceiling b_hi = 64·2^(k-1) (k=0: ≤ 64), has index
    // OFFSET[k] + (s - 1 - BAND_FLOOR[k]) / STEP[k].
    let eff = if size == 0 { 1 } else { size };
    // band k covers sizes (64·2^(k-1), 64·2^k] (band 0: ≤ 64) — found by
    // a bounded walk (≤ 6 steps; obviously correct, no bit-length edge
    // cases: 64 = 2^6 has bits 7 but belongs to band 0)
    let mut band = 0usize;
    while band < 6 && eff > (64usize << band) {
        band += 1;
    }

    // class index: OFFSET + (s - FLOOR - 1) / STEP — the first class of
    // band k is FLOOR + STEP (e.g. band 1: 64+16 = 80)
    // proven bound: band < 7 == BAND.len() (walk caps at 6)
    #[allow(clippy::indexing_slicing)]
    let (floor, step, off) = (BAND_FLOOR[band], BAND_STEP[band], BAND_OFFSET[band]);
    let idx = off + (eff - floor - 1) / step;

    // alignment filter: walk forward (≤ 4 entries per band, ≤ 6 bands)
    let mut i = idx;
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
