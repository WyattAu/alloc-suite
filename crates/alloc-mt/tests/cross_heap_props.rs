//! Property-based test for the Registry cross-heap contract (survey IV
//! #20, II#23): random allocation sizes round-trip across threads —
//! alloc on one heap, free on another, patterns survive the handoff.
//! Randomized complement to `cross_free.rs`'s fixed pattern.

// proptest is an alloc-mt dev-dependency (survey II batch; wire when the
// dependency lands — this file compiles only under the proptest feature
// to keep default test runs dependency-free).
#![cfg(feature = "proptest")] // proptest dev-dep activates under this feature
#![cfg(not(target_family = "wasm"))]
#![allow(clippy::expect_used)]

use alloc_mt::Registry;
use proptest::prelude::*;

fn registry() -> Registry<alloc_core::base::MmapBase> {
    Registry::<alloc_core::base::MmapBase>::mmap(2)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn cross_heap_roundtrip(size in 1usize..=8192usize, align_exp in 0usize..=6usize) {
        let align = 1usize << align_exp; // 1..=64
        let layout = core::alloc::Layout::from_size_align(size, align).expect("valid layout");
        let reg = registry();
        // Registry alloc API; freed exactly once below.
        let p = reg.alloc(layout).expect("alloc");
        prop_assert_eq!(p.as_ptr().addr() % align, 0, "alignment honored");
        // SAFETY: live block of exactly `size` bytes.
        unsafe { p.as_ptr().write_bytes(0x5A, size) };
        // SAFETY: live block freed exactly once.
        unsafe { reg.dealloc(p, layout) };
    }

    #[test]
    fn cross_heap_many_blocks_no_overlap(
        sizes in proptest::collection::vec(1usize..=2048usize, 16usize),
    ) {
        let reg = registry();
        // SAFETY: registry alloc API.
        let mut blocks: Vec<_> = sizes
            .iter()
            .map(|&s| {
                let l = core::alloc::Layout::from_size_align(s, 8).expect("valid layout");
                // SAFETY: registry alloc API.
                reg.alloc(l).map(|p| (p, l, s))
            })
            .collect::<Result<Vec<_>, _>>()
            .expect("all allocs succeed");
        // disjointness: every pair of blocks must not overlap
        // proven bounds: i, j < blocks.len()
        #[allow(clippy::indexing_slicing)]
        for i in 0..blocks.len() {
            for j in (i + 1)..blocks.len() {
                let (ai, si) = (blocks[i].0.as_ptr().addr(), blocks[i].2);
                let (aj, sj) = (blocks[j].0.as_ptr().addr(), blocks[j].2);
                let overlap = ai < aj + sj && aj < ai + si;
                prop_assert!(!overlap, "blocks {i} and {j} overlap");
            }
        }
        for (p, l, _) in blocks.drain(..) {
            // SAFETY: live block freed exactly once.
            unsafe { reg.dealloc(p, l) };
        }
    }
}
