# ENGINE DEFENSES — what each self-protection does

The engine carries defense-in-depth since the defect-#7/#8 arcs. This
table is the spec of that behavior: what triggers each defense, what it
does, and whether it is permanent or probe-only.

| Defense | Trigger | Behavior | Permanence |
|---|---|---|---|
| **CHAIN-CORRUPT guard** (alloc_small) | `heads[sid]` or next > span slot count | Records DIAG values, returns `Oom` (never dereferences the wild head) | **Permanent** (total-function discipline) |
| **Span/class coherence** (alloc_small) | span on class-c list serves another class | Records (sid, requested, real), detaches, files under real class, continues | **Permanent** |
| **Meta/registry cross-check** (dealloc_small, free_remote_chain) | meta sid/sp/idx disagrees with registry | Drops the free (contract violation), counts it | **Permanent** |
| **Retirement purge** (retire_span) | sid appears in any class list besides its own | Purges every occurrence across all 32 lists; counts stale purges | **Permanent** |
| **K7 coherence oracle** (debug_assert) | `heads`/`used`/`spans` lengths diverge | Panics with the lengths (debug builds) | **Permanent** (debug only) |
| **Shadow ownership** (`diag-ring`) | same block allocated twice / freed twice | Counts double-alloc/double-free + last address | Probe (feature) |
| **Heads-write ring** (`diag-ring`) | every `heads` store | Records (site, sid, value); dumpable on abort | Probe (feature) |
| **Op ring** (global wrapper) | every alloc/dealloc | Records (op, size, align, ptr-lo) | Probe (permanent print on abort) |
| **OOM site counters** | every `StError::Oom(site)` | The error carries its site; the global wrapper prints it | Probe (site ids should become an enum) |

## Policy
- A defense that converts UB into a bounded failure (guard, coherence,
  cross-check) is **permanent**: the failure mode is part of the
  contract, documented in the crate docs.
- A probe that records history (ring, shadow, counters) stays behind
  `diag-ring` unless its cost is measured to zero.
- Every defense has a counter, and every counter is **read somewhere**
  (report line, abort print, or test assertion). An unread counter is a
  silent mask — the #8 lesson (608k heals went unnoticed because nothing
  read them).
