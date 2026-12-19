//! Kani verification harnesses (A3 proof tier, model checking).
//!
//! The substrate's contract — the class table serves every small layout
//! with a minimal, aligned class; the super-page masking identities hold
//! over the whole address space; the mmap placement math never escapes
//! its mapping — is checked EXHAUSTIVELY over symbolic inputs, which
//! property tests only sample. Run with `cargo kani -p alloc-core
//! --all-features`; results are recorded in REQUIREMENTS.md.
//!
//! Bounds (recorded here and in REQUIREMENTS.md):
//! - class sizes/aligns: symbolic `u16`, capped to ≤ 4096 (the table's
//!   domain) — the u16 source keeps the solver domain finite
//! - addresses: symbolic full `usize` (bitvector domain; the masking
//!   identities are the thing being proven, so no assumption beyond
//!   page-alignment where the seam contract states it)
//! - placement inputs: `r0` page-aligned symbolic; `over_page` a pow2
//!   multiple of PAGE bounded ≤ 32 MiB; `bytes` ≤ over_page; `align` a
//!   pow2 in PAGE..=2 MiB
//! - unwind: 64 everywhere (class scan is 32 iterations; no heap, no
//!   string machinery — the alloc-kit parser wall does not apply here)
//!
//! Retired/attempted: K2's original composition claim (`span_base −
//! superpage_base < SPAN_BYTES`) was mathematically wrong (the offset is
//! `idx << SPAN_BITS`, up to 31 spans) — kani found the counterexample
//! on first run; corrected to equality form. K5 initially panicked on
//! near-MAX addresses (`next_multiple_of` overflow) — `placement` made
//! total via `checked_next_multiple_of` (I9). Runtime-formatted assert
//! messages pull core::fmt into the goto program and trip kani-internal
//! sanity checks (the alloc-kit wall): static messages only here.

#[cfg(kani)]
mod verify {
    use crate::base::mmap::MmapBase;
    use crate::base::Region;
    use crate::class::{class_align, class_for, class_size, pow2_divisor, MAX_SMALL};
    use crate::superpage::{
        is_meta_span, meta_addr, meta_offset, span_base, span_index, superpage_base, META_SPAN,
        SPANS_PER_SUPER, SPAN_BITS, SPAN_BYTES,
    };

    const PAGE: usize = 4096;

    /// K1: `class_for` total contract over the whole table domain —
    /// size ≤ 4096, pow2 align ≤ 4096. Any `Some` satisfies size, align,
    /// and minimality; any `None` means no class serves.
    #[kani::proof]
    #[kani::unwind(64)]
    fn k1_class_for_contract_is_exact() {
        let size: u16 = kani::any();
        kani::assume(size >= 1);
        kani::assume(size as usize <= MAX_SMALL);
        let a_raw: u16 = kani::any();
        let align = (a_raw as usize).next_power_of_two();
        kani::assume(align <= MAX_SMALL);
        let size = size as usize;

        match class_for(size, align) {
            Some(i) => {
                assert!(class_size(i) >= size, "K1 size");
                assert!(class_align(i) >= align, "K1 align");
                let mut j = 0;
                while j < i {
                    let serves = class_size(j) >= size && class_align(j) >= align;
                    assert!(!serves, "K1 minimality");
                    j += 1;
                }
            }
            None => {
                let mut i = 0;
                while i < crate::class::CLASS_COUNT {
                    let s = crate::class::class_size(i);
                    assert!(
                        !(s >= size && pow2_divisor(s) >= align),
                        "K1 totality: a serving class was refused"
                    );
                    i += 1;
                }
            }
        }
    }

    /// K2: masking identities over the full symbolic address space —
    /// span index bounded, span base contains the address.
    #[kani::proof]
    #[kani::unwind(1)]
    fn k2_span_masking_identities_hold() {
        let a: usize = kani::any();
        let idx = span_index(a);
        assert!(idx < SPANS_PER_SUPER, "I3");
        let b = span_base(a);
        assert!(b <= a, "I4 lower");
        assert!(a - b < SPAN_BYTES, "I4 upper");
        assert!(
            superpage_base(a) & (crate::superpage::SUPER_BYTES - 1) == 0,
            "I5"
        );
        // composition: span base is inside the same super-page
        assert!(
            b - superpage_base(a) < crate::superpage::SUPER_BYTES,
            "I4 composition bound"
        );
        assert!(
            b - superpage_base(a) == span_index(a) << SPAN_BITS,
            "I4 composition equality"
        );
    }

    /// K3: metadata addressing stays inside the metadata span for any
    /// address and any span index.
    #[kani::proof]
    #[kani::unwind(1)]
    fn k3_meta_addressing_in_bounds() {
        let a: usize = kani::any();
        let base = superpage_base(a);
        let ma = meta_addr(a);
        assert!(ma - base + 32 <= SPAN_BYTES, "I6 in-bounds");
        assert!(
            is_meta_flag(a) == (span_index(a) == META_SPAN),
            "meta span is exactly span 0"
        );
        let idx: usize = kani::any();
        kani::assume(idx < SPANS_PER_SUPER);
        assert!(meta_offset(idx) + 32 <= SPAN_BYTES, "I6 offset");
    }
    /// K4: `Region` is total and containment-consistent.
    #[kani::proof]
    #[kani::unwind(1)]
    fn k4_region_contract() {
        let start: usize = kani::any();
        let bytes: u32 = kani::any();
        if let Some(nz) = core::num::NonZeroUsize::new(bytes as usize) {
            if let Some(r) = Region::new(start, nz) {
                assert!(r.start() == start);
                assert!(r.bytes() == bytes as usize);
                assert!(r.end() == start + bytes as usize);
                assert!(r.contains(start));
                assert!(r.contains(r.end() - 1));
                assert!(!r.contains(r.end()));
            }
        }
    }

    /// K5: the mmap placement math — the audited seam's arithmetic —
    /// never places the live region outside its kernel mapping, and the
    /// trims are page-aligned and disjoint from the live range.
    #[kani::proof]
    #[kani::unwind(2)]
    fn k5_placement_stays_inside_the_mapping() {
        let raw: usize = kani::any();
        let r0 = raw & !(PAGE - 1); // page-aligned base (seam contract)
        let op_raw: usize = kani::any();
        let over_page = PAGE + ((op_raw % (8 * 1024 * 1024 / PAGE)) * PAGE); // 4Ki..8Mi, page-multiple
        let bytes: usize = kani::any();
        kani::assume(bytes >= 1);
        kani::assume(bytes <= over_page);
        // seam precondition (ADR-0007): the kernel mapping fits the
        // address space — sys_reserve's mmap result is validated by
        // Region::new before placement is ever called
        kani::assume(r0.checked_add(over_page).is_some());
        let a_log: usize = kani::any();
        let align = PAGE << (a_log % 13); // 4Ki..=32Mi, pow2
        kani::assume(align <= 32 * 1024 * 1024);

        if let Some((start, head, tail_start, tail_len)) =
            MmapBase::placement(r0, over_page, bytes, align)
        {
            assert!(start % align == 0, "placement start meets alignment");
            assert!(start >= r0, "live region inside mapping (lower)");
            assert!(head < align, "head never exceeds headroom");
            assert!(head % PAGE == 0, "head trim page-aligned");
            assert!(
                start + bytes <= tail_start,
                "live region inside mapping (upper)"
            );
            assert!(tail_start % PAGE == 0, "tail trim page-aligned");
            assert_eq!(
                tail_start + tail_len,
                r0 + over_page,
                "trims exactly the mapping"
            );
            assert!(
                head + bytes + tail_len <= over_page,
                "trims never over-cover"
            );
        }
    }

    // helper: is_meta_span re-exported name stabilization
    use crate::superpage::is_meta_span as is_meta_flag;
}
