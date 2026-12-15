# alloc-core REQUIREMENTS

Status: v0 (2026-12-15) · Verification tiers: unit (cargo test), property
(proptest), model (kani), interpreted (miri), proof (lean — pending)

## REQ-CORE-001 — super-page/span geometry

2 MiB super-pages, 64 KiB spans (32 per super-page), span 0 reserved for
metadata; `ptr → span meta` is masking arithmetic only (I3–I6).

- Unit tier: tests/geometry.rs i3/i4/i5/i6 — **green**
- Property tier: tests/props.rs p2 — **green**
- Model tier: K2/K3 (full symbolic address space) — see kani log
- Lean: queued (arithmetic totality, S5.10 pull-forward target)

## REQ-CORE-002 — size-class table

32 classes, 8 B..4 KiB; `class_for(size, align)` serves the minimal
class meeting size and pow2-alignment; served alignment = largest pow2
dividing the class size (I8); refusal ⇒ dedicated/large path (I2).

- Unit tier: tests/geometry.rs i1/i2/i8 — **green** (exhaustive 0..=4096)
- Property tier: tests/props.rs p1/p3 — **green**
- Model tier: K1 (symbolic u16 domain) — see kani log
- Lean: queued (I8+I2 composition is the first theorem)

## REQ-CORE-003 — base allocator seam (ADR-0007)

`Region` handles are total and containment-consistent (K4). The mmap
placement math never places a live region outside its kernel mapping;
trims are page-aligned and exactly cover the rest of the mapping (K5).
Reservations are zero-filled (I10, kernel contract, touch-tested).
`unsafe` is confined to 2 functions in base/mmap.rs with scoped allows
and a counted budget; `StaticBase` is 100% safe with an exactly-once
atomic claim (loom-checked).

- Unit tier: tests/base_static.rs (4), tests/base_mmap.rs (3, unix) — **green**
- Model tier: K4/K5 + loom claim-exactly-once — **all verified**
- Miri tier: lib + geometry + base_static under miri — **green**
  (nightly-2026-03-01; base_mmap excluded — kernel calls)

## Kani findings log (harness-level honesty)

- K2's original "composition" claim (`span_base − superpage_base <
  SPAN_BYTES`) was **mathematically false** — the offset is
  `idx << SPAN_BITS`, up to 31×64 KiB. Kani found the counterexample on
  the first run; unit tests (100k sampled addresses) never asserted the
  wrong bound at a violating address. Corrected to the equality form
  (`== idx << SPAN_BITS`, bound `< SUPER_BYTES`). Record kept: the
  model-checking tier caught a harness bug the sampling tier could not.
- K5 initially panicked on near-`usize::MAX` addresses
  (`next_multiple_of` overflow in `placement`). Fixed by making
  `placement` total (`checked_next_multiple_of`, I9) — code improvement,
  not just harness hygiene.
- Runtime-formatted assert messages pull core::fmt into the goto
  program and trip kani-internal sanity checks (alloc-kit documented the
  same wall): harnesses use static messages only.

## Verification log

| date | tier | scope | result |
|---|---|---|---|
| 2026-12-15 | unit | full suite (all features) | green |
| 2026-12-15 | wasm | geometry + base_static under wasmtime/wasip1 | green (12 tests) |
| 2026-12-15 | property | p1/p2/p3, proptest defaults | green |
| 2026-12-15 | loom | StaticBase claim-exactly-once, 2 threads | green |
| 2026-12-15 | miri | lib + geometry + base_static | green |
| 2026-12-15 | kani | K1–K5, 0.67.0, all-features | **5/5 VERIFICATION SUCCESSFUL** |
