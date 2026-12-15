# ADR-0007: the OS seam — where alloc-core's `unsafe` lives

Status: DECIDED (2026-12-15) · Amends: nothing · Relates: ADR-0000,
workspace lint posture (`unsafe_code` deny at workspace root)

## Context

alloc-core v0 is 100% safe. To actually own memory it needs `mmap`/
`munmap` — the first audited `unsafe` in the suite. The workspace
posture denies `unsafe_code` at the root (mirroring alloc-kit); the
roadmap (§10, §12) sanctions per-crate exceptions with ADR justification
and a tracked unsafe-surface budget.

## Decision

1. **One crate, one seam family.** The OS seam lives only in
   `alloc-core/src/base/` (feature `base-mmap`, `cfg(unix)` content).
   No other module in alloc-suite may add `unsafe` without a new ADR.
2. **Lint mechanism.** alloc-core's Cargo `[lints.rust]` sets
   `unsafe_code = "allow"` (justified here); the crate root re-tightens
   with `#![deny(unsafe_code)]`; only the two FFI wrapper functions
   carry scoped `#[allow(unsafe_code)]`. Everything else in the crate
   stays forbidden.
3. **Seam inventory (budget = 2 functions, v0):**
   | fn | calls | safety argument |
   |---|---|---|
   | `MmapBase::sys_reserve` | `mmap(PROT_READ\|WRITE, MAP_PRIVATE\|ANONYMOUS)` | kernel guarantees a fresh, zero-initialized, page-backed reservation or MAP_FAILED; length/overflow checked before the call; fd = −1, offset = 0 per `mmap(2)` |
   | `MmapBase::sys_trim` (+`release`) | `munmap` | range lies entirely inside the kernel reservation returned by `sys_reserve`; page-aligned by construction (alignment arithmetic before the call); double-release prevented by trait contract, asserted in debug |
4. **Zeroing invariant (I10).** `MAP_ANONYMOUS` ⇒ reserved memory is
   zero-filled and lazily paged; alloc-st's `alloc_zeroed` fast path may
   rely on it.
5. **Alignment scheme.** Alignment > page: over-reserve
   `bytes + align`, round the kernel base up to the requested
   alignment, `munmap` head and tail. Overflow-checked arithmetic;
   on overflow → `BaseError::Overflow`, no call made.
6. **wasm exclusion.** The seam is `cfg(unix)`; wasm builds (io-lanes)
   never compile it. wasm backing arrives in alloc-wasm (S3.09) via
   `Memory.grow` — a different, separately-ADR'd seam.
7. **Miri gate (S1.04).** The seam functions run under miri in CI; FFI
   calls are stubbed via a `sys` trait indirection so miri can exercise
   the arithmetic paths deterministically (real-kernel runs are the
   integration tests' job).
8. **Unsafe budget.** CI counts `unsafe` occurrences in alloc-suite;
   the budget is: 2 wrapper fns + the trait's `unsafe fn release`
   declaration + scoped test usage. Growth requires an ADR amend.

## Consequences

- alloc-core stops being "no unsafe" and becomes "unsafe confined to
  `base/`, counted, miri-gated" — README wording updated accordingly.
- `StaticBase` (feature `base-static`) stays 100% safe: backing comes
  from `&'static [Cell<u8>]`, addresses taken via safe `.addr()`.
- The trait `release` is `unsafe fn` by contract (single-release,
  ownership), the standard allocator-trait pattern; implementations
  enforce it with debug assertions until alloc-st owns real tracking.
