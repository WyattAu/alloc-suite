//! Model tests for the invariant table (docs/INVARIANTS.md).
//! Deterministic: a local frozen LCG, no std-random dependency.

use alloc_core::class::{
    class_align, class_for, class_size, pow2_divisor, table_is_strictly_increasing, waste, CLASSES,
    CLASS_COUNT, MAX_SMALL, MIN_ALIGN,
};
use alloc_core::superpage::{
    is_meta_span, meta_addr, meta_offset, span_base, span_index, superpage_base, META_BYTES,
    META_SPAN, SPANS_PER_SUPER, SPAN_BYTES, SUPER_BYTES,
};

/// Frozen deterministic stream for address sampling (`SplitMix64` clone —
/// test-local so alloc-core keeps zero dependencies).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

const I1_MIN: usize = 8;

#[test]
fn i1_table_wellformed() {
    assert!(table_is_strictly_increasing(), "I1: table must increase");
    assert_eq!(CLASSES.len(), CLASS_COUNT);
    assert!(
        CLASSES.first().copied().unwrap_or(0) >= I1_MIN,
        "I1: min class"
    );
    assert!(
        CLASSES.last().copied().unwrap_or(0) <= MAX_SMALL,
        "I1: max class"
    );
    assert_eq!(
        class_align(usize::MAX),
        0,
        "total function: OOB index serves 0"
    );
    assert_eq!(
        class_size(usize::MAX),
        0,
        "total function: OOB index serves 0"
    );
    assert!(MIN_ALIGN <= CLASSES.first().copied().unwrap_or(0));
}

#[test]
fn i2_class_for_contract_exhaustive() {
    let aligns = [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096];
    for size in 0..=MAX_SMALL {
        for &align in &aligns {
            if let Some(i) = class_for(size, align) {
                assert!(
                    class_size(i) >= size,
                    "I2 size: {size} align {align} idx {i}"
                );
                assert!(
                    class_align(i) >= align,
                    "I2 align: {size}/{align} idx {i} serves {}",
                    class_align(i)
                );
                // minimality: no smaller class satisfies both
                for j in 0..i {
                    let serves = class_size(j) >= size && class_align(j) >= align;
                    assert!(!serves, "I2 minimal: {j} also serves {size}/{align}");
                }
            } else {
                // None is legal only when nothing in the table serves it
                let any_serves = CLASSES
                    .iter()
                    .any(|&s| s >= size && pow2_divisor(s) >= align);
                assert!(!any_serves, "I2 totality: {size}/{align} should be served");
            }
        }
    }
    // out-of-scope requests refuse cleanly (dedicated path upstream)
    assert_eq!(class_for(MAX_SMALL + 1, 1), None);
    assert_eq!(class_for(8, MAX_SMALL + 1), None);
    assert_eq!(class_for(8, 0), None);
}

#[test]
fn i3_span_index_bounded() {
    let mut rng = Lcg(0xC0FE);
    for _ in 0..100_000 {
        #[allow(clippy::cast_possible_truncation)] // address sampling, wasm32 truncation is fine
        let a = rng.next() as usize;
        assert!(span_index(a) < SPANS_PER_SUPER, "I3 at {a:#x}");
    }
    for &a in &[
        0usize,
        SUPER_BYTES - 1,
        SUPER_BYTES,
        usize::MAX,
        64 * 1024,
        64 * 1024 - 1,
    ] {
        assert!(span_index(a) < SPANS_PER_SUPER, "I3 edge {a:#x}");
    }
}

#[test]
fn i4_span_base_contains_addr() {
    let mut rng = Lcg(0xBEEF);
    for _ in 0..100_000 {
        #[allow(clippy::cast_possible_truncation)] // address sampling, wasm32 truncation is fine
        let a = rng.next() as usize;
        let b = span_base(a);
        assert!(b <= a, "I4 lower at {a:#x}");
        assert!(a - b < SPAN_BYTES, "I4 upper at {a:#x}");
    }
    assert_eq!(span_base(0), 0);
    assert_eq!(span_base(usize::MAX), span_base(usize::MAX));
    let last_span_base = span_base(usize::MAX);
    assert_eq!(usize::MAX - last_span_base, SPAN_BYTES - 1, "I4 top edge");
}

#[test]
fn i5_superpage_base_aligned() {
    let mut rng = Lcg(0xD00D);
    for _ in 0..100_000 {
        #[allow(clippy::cast_possible_truncation)] // address sampling
        let a = rng.next() as usize;
        assert_eq!(superpage_base(a) % SUPER_BYTES, 0, "I5");
    }
    assert_eq!(superpage_base(0), 0);
    assert_eq!(superpage_base(SUPER_BYTES - 1), 0);
    assert_eq!(superpage_base(SUPER_BYTES), SUPER_BYTES);
}

#[test]
fn i6_meta_in_bounds_and_consistent() {
    // runtime restatement of the const assertion in superpage.rs (I6 docs)
    const { assert!(META_BYTES <= SPAN_BYTES, "metadata must fit the meta span") };
    for idx in 0..SPANS_PER_SUPER {
        assert!(meta_offset(idx) + 32 <= META_BYTES, "I6 idx {idx}");
    }
    let mut rng = Lcg(0xFACE);
    for _ in 0..50_000 {
        #[allow(clippy::cast_possible_truncation)] // address sampling, wasm32 truncation is fine
        let a = rng.next() as usize;
        let idx = span_index(a);
        let expected = superpage_base(a) + idx * 32;
        assert_eq!(meta_addr(a), expected, "I6 consistency at {a:#x}");
        assert!(
            meta_addr(a) - superpage_base(a) + 32 <= SPAN_BYTES,
            "I6 bounds"
        );
    }
    // meta span is span 0, and only span 0
    assert!(is_meta_span(superpage_base(123)));
    assert!(!is_meta_span(superpage_base(123) + SPAN_BYTES));
    assert_eq!(META_SPAN, 0);
}

#[test]
fn i8_class_align_is_pow2_divisor() {
    fn gcd(mut a: usize, mut b: usize) -> usize {
        while b != 0 {
            let r = a % b;
            a = b;
            b = r;
        }
        a
    }
    for (idx, &s) in CLASSES.iter().enumerate() {
        assert_eq!(
            pow2_divisor(s),
            s & s.wrapping_neg(),
            "pow2 divisor identity"
        );
        assert_eq!(
            pow2_divisor(s),
            gcd(s, SPAN_BYTES),
            "I8: slot align == gcd(s, span align), idx {idx}"
        );
        assert!(class_align(idx) >= MIN_ALIGN || s < MIN_ALIGN, "I8 floor");
    }
}

#[test]
fn i9_totals_never_panic_degenerate_inputs() {
    // zero-size, huge values, zero align — all total by contract
    let _ = class_for(0, 1);
    let _ = class_for(usize::MAX, 1);
    let _ = class_for(1, usize::MAX);
    let _ = waste(0, 0);
    let _ = waste(usize::MAX, usize::MAX);
    let _ = superpage_base(usize::MAX);
    let _ = span_base(usize::MAX);
    let _ = meta_addr(usize::MAX);
}
