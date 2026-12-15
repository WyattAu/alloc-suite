# alloc-core invariant table

omni-heap pattern: every invariant is asserted by a model test here, is
kani-ready (S1.04 wraps them in bounded proofs over the full input
space), and is queued for Lean where arithmetic makes proof cheap.
Status column is per-claim honesty: tests prove samples; kani proves
bounds; Lean proves totality.

| id | invariant | mechanism | test | kani | lean |
|----|-----------|-----------|------|------|------|
| I1 | `CLASSES` strictly increasing, all ≥ 8, ≤ 4096 | const assertion + test | tests/geometry.rs::i1 | kani over table indices | trivial (finite table) |
| I2 | `class_for(s,a) = Some(i)` ⇒ `class_size(i) ≥ s` ∧ `class_align(i) ≥ a` | test, exhaustive s ∈ 0..=4096, a ∈ {1,2,4,8,16,32..4096} | tests/geometry.rs::i2 | kani full usize range under bound | queued |
| I3 | `span_index(a) < 32` for all a | masking identity | tests/geometry.rs::i3 | kani over address space | queued (arithmetic totality) |
| I4 | `span_base(a) ≤ a < span_base(a)+64Ki` | masking identity | tests/geometry.rs::i4 | kani | queued |
| I5 | `superpage_base(a) % 2MiB == 0` | masking identity | tests/geometry.rs::i5 | kani | queued |
| I6 | `meta_offset(i) + size_of::<SpanMeta>() ≤ META_BYTES ≤ META_SPAN bytes` for all i < 32 | const assertions + test | lib.rs const_assert + tests/geometry.rs::i6 | kani | queued |
| I7 | metadata spans are never allocatable | API design (no carve API yet) — enforced when carving lands (S1.09) | — | — | — |
| I8 | served alignment of class `s` = largest pow2 dividing `s` = `gcd(s, 64Ki)` for slot k at `base+k·s` | identity + carve-time check (S1.09) | tests/geometry.rs::i8 | kani | **first Lean target** |
| I9 | every function is total (no panic, no unwrap, no slicing) | clippy deny + miri (S1.04) | CI | — | — |
| I10 | `MmapBase` reservations are zero-filled and lazily paged | kernel contract (`MAP_ANONYMOUS`) + touch test | tests/base_mmap.rs::mmap_reserve_touch_release | n/a (kernel) | n/a |

## Lean plan (S5.10, pulled forward opportunistically)

First theorem: I8 + I2 composition — "the class table maps every
`(size, align)` with `size ≤ 4096 ∧ align ≤ 4096` to a class that is
(i) large enough, (ii) aligned enough, (iii) minimal." Statement is
arithmetic over a 32-entry table; omni-heap's `Proofs.lean` is the
template (os-core/proofs/).
