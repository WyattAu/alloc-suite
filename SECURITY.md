# SECURITY.md — threat model & safety surface

Status: draft (2026-12-23). alloc-suite is a memory allocator: its
"security" is its memory-safety surface.

## Trust boundary
`StAlloc`/`Registry`/`GlobalStAlloc` APIs are `unsafe` contracts: the
caller promises matching layout, no double free, single-thread discipline
(REQ-ST-005). Everything the allocator promises is *conditional on those
contracts*; the allocator's job is to never make things worse when they
are violated (defense-in-depth, docs/ENGINE-DEFENSES.md).

## Attacker-controlled inputs
In a deployed allocator, `layout` (size, align) and the free sequence can
be attacker-influenced (e.g. a service allocating per request). Our
position:
- size/align are validated (`class_for` is total; dedicated path checks
  span fit; alignment honored by construction).
- over-aligned and huge-align requests are handled (kani + fuzz pending).
- double-free / foreign-free: bounded failure (guards drop the free),
  never UB (the #8 arc hardened exactly this).

## What we do NOT claim
- No hardening against a compromised *caller* (that is alloc-secure's
  lane, G4).
- No cryptographic properties.
- `GlobalStAlloc` is single-threaded by contract; using it from
  multiple threads is a contract violation (the harness gates this at
  runtime where it can).

## Unsafe surface
The ADR-0011 seam budget: alloc-core base seam (2 fns), alloc-st raw seam
(4 fns post-ADR-0013), plus documented test/example allows. Enforced by
workspace lints (`unsafe_code = deny` + per-site allows with justification)
and audited in docs/ENGINE-DEFENSES.md.

## Reporting
Memory-safety bugs: file via the repo's issue tracker with a reproducer
(seed-pinned if from the bench). UB reports from miri/ASAN are first-class
citizens, not noise.
