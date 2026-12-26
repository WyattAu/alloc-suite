//! Property tests (P-tier): random sampling between the unit tier's
//! exhaustive small cases and kani's exhaustive symbolic proofs.
//! These are the safety net for values kani's bounds exclude and the
//! unit tests don't enumerate.

// Native-only: proptest uses OS threads/rng unavailable on wasm32 (io-lanes);
// its coverage overlaps kani's bounded-symbolic domain and the exhaustive
// unit tier.
#![cfg(not(target_family = "wasm"))]

use proptest::prelude::*;

use alloc_core::class::{class_align, class_for, class_size, pow2_divisor, MAX_SMALL};
use alloc_core::superpage::{span_base, span_index, superpage_base, SPANS_PER_SUPER, SPAN_BYTES};

prop_compose! {
    fn arb_small_size()(s in 1usize..=MAX_SMALL) -> usize { s }
}
prop_compose! {
    fn arb_pow2_align()(e in 0usize..=12usize) -> usize { 1usize << e } // 1..=4096
}
prop_compose! {
    #[allow(clippy::cast_possible_truncation)] // address sampling, wasm32 truncation fine (native-only file)
    fn arb_addr()(a in any::<u64>()) -> usize { a as usize }
}

proptest! {
    /// P1: `class_for` never under-serves, never mis-aligns, is minimal.
    #[test]
    fn p1_class_for_contract(size in arb_small_size(), align in arb_pow2_align()) {
        if let Some(i) = class_for(size, align) {
            prop_assert!(class_size(i) >= size);
            prop_assert!(class_align(i) >= align);
            for j in 0..i {
                prop_assert!(!(class_size(j) >= size && class_align(j) >= align), "minimality at {j}");
            }
        }
    }

    /// P2: masking identities over arbitrary addresses.
    #[test]
    fn p2_masking_identities(addr in arb_addr()) {
        prop_assert!(span_index(addr) < SPANS_PER_SUPER);
        let b = span_base(addr);
        prop_assert!(b <= addr);
        prop_assert!(addr - b < SPAN_BYTES);
        prop_assert_eq!(superpage_base(addr) % alloc_core::superpage::SUPER_BYTES, 0);
        let _ = pow2_divisor(addr); // total-function smoke
    }

    /// P3: alignment identity (I8) over arbitrary sizes.
    #[test]
    fn p3_pow2_divisor_is_gcd_with_span(s in any::<u64>()) {
        #[allow(clippy::cast_possible_truncation)] // bounded to MAX_SMALL below
        let s = (s % (MAX_SMALL as u64 + 1)) as usize;
        if s == 0 { return Ok(()); }
        let mut gcd = (s, SPAN_BYTES);
        while gcd.1 != 0 { let r = gcd.0 % gcd.1; gcd = (gcd.1, r); }
        prop_assert_eq!(pow2_divisor(s), gcd.0);
        prop_assert!(span_base(s) + SPAN_BYTES > s);
    }
}
