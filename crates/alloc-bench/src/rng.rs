//! Frozen `SplitMix64` stream — the chaos-kit determinism pattern.
//!
//! Same seed + same call sequence = same schedule, on every run, on every
//! machine. No RNG dependency, no platform drift. Modulo narrowing is
//! acceptable here: this stream schedules benchmark load, not security
//! decisions; the bias it introduces is identical across runs and across
//! allocators, so it cannot favor one competitor.

/// Deterministic PRNG (`SplitMix64`, constants fixed by Steele et al.).
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Create a stream from a fixed seed.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Next raw 64-bit value; advances the frozen stream.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform-ish value in `0..n` (n > 0). See module docs re: bias.
    #[must_use]
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }

    /// `true` with probability `pct` percent (0..=100).
    #[must_use]
    pub fn percent(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

#[cfg(test)]
mod tests {
    use super::SplitMix64;

    #[test]
    fn frozen_stream_is_reproducible() {
        let mut a = SplitMix64::new(0xDA7A);
        let mut b = SplitMix64::new(0xDA7A);
        for _ in 0..64 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn seed_changes_stream() {
        let mut a = SplitMix64::new(1);
        let mut b = SplitMix64::new(2);
        // wrapping fold: the raw stream values sum past u64::MAX and a
        // plain `.sum()` would panic under debug overflow checks
        // (miri/CI found this — profile-dependent test results are a
        // test bug, not an engine signal)
        let av = (0..16).fold(0u64, |acc, _| acc.wrapping_add(a.next_u64()));
        let bv = (0..16).fold(0u64, |acc, _| acc.wrapping_add(b.next_u64()));
        assert_ne!(av, bv);
    }

    #[test]
    fn below_stays_in_range() {
        let mut r = SplitMix64::new(7);
        for n in [1u64, 2, 3, 100, 1000] {
            for _ in 0..100 {
                assert!(r.below(n) < n);
            }
        }
    }
}
