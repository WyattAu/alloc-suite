# POST-FIX PROOF template

Every defect fix in this program lands with the same four-part proof.
Defect #8 is the worked example; fill the template for each new fix.

## 1. Root cause, proven (not inferred)
State the mechanism and the *measurement* that proved it. "X because the
counters showed A→0 when B changed" beats "X because it looked wrong".

> #8: alloc-heals=608,844 with meta-class-mismatch=0 proved dealloc was
> clean and the cycle was alloc-side; the mechanism (double-listing →
> sid recycle → stale cross-class entry) followed from which counter
> moved.

## 2. Regression test that FAILS on the parent commit
The test must be red before the fix and green after. Name the command.

## 3. Counter that proves the class is gone
The instrument from the chase stays, and the ledger records its before/
after.

> #8: alloc-heals 608,844 → 0; stale purges 0.

## 4. Permanent defense (if the class can recur)
If the invariant can be violated again by future code, the guard that
bounds the damage stays, with its behavior in docs/ENGINE-DEFENSES.md.

## Commit shape
```
fix(<crate>): <one-line mechanism>

<proven root cause paragraph>
- regression: <test name> (red on <parent>, green on <this>)
- counter: <name> <before> -> <after>
- defense kept: <guard> (documented in ENGINE-DEFENSES)
```
