# alloc-st REQUIREMENTS

Status: v0 (2026-12-15) · Verification tiers: unit, replay (determinism),
wasm (wasmtime), miri · Parent: docs/ROADMAP-5Y.md S1.09 (built early
under ADR-0000)

## REQ-ST-001 — span carving

Spans (64 KiB) are carved from 2 MiB super-pages on demand; span 0 is
never allocated (metadata); freed spans return to their super-page;
fully-free super-pages would return to the base (S1.09 v1 — the
release-to-base path is stubbed until S3's decommit policy, marked by
the free-list bookkeeping already in place).

- Unit tier: tests/st_basic.rs::span_exhaustion_carves_a_new_span — green
- Miri tier: freelist + meta writes under miri — see verification log

## REQ-ST-002 — small-object engine

`class_for` selects the span's size class; alloc pops the intrusive
freelist; free pushes back into the owning span's freelist (span found
by masking — zero per-allocation header); full spans move to a full
list and re-enter service on their next free.

- Unit tier: tests/st_basic.rs (alloc distinctness, LIFO reuse, class
  separation via span meta) — **green**
- Free-path resolution: O(1) via `SpanMeta.reserved[0]` (registry id
  written at carve; read with state/class/used in one pass)
- Miri tier: engine end-to-end — see verification log

## REQ-ST-003 — dedicated paths

Sizes ≤ 64 KiB / alignment ≤ 64 KiB carve a dedicated span (single
object, class_idx 0); larger or over-aligned-beyond-span requests go
straight to the base and are tracked exactly. Refusal semantics honest:
StaticBase's single claim means heap-space exhaustion returns
`StError::Oom` (mapped to null by the `global` wrapper).

- Unit tier: tests/st_basic.rs::large_objects_take_the_dedicated_path — green

## REQ-ST-004 — determinism

Same op sequence on a fresh instance ⇒ bit-identical addresses
(single-threaded LIFO, no randomness). This is the substrate of the G1
determinism gate and trade-tester replay.

- Replay tier: tests/st_replay.rs (pure alloc replay + alloc/free
  replay) — **green**

## REQ-ST-005 — single-threaded contract

`StAlloc` fast paths take `&mut self`; the `global` wrapper's `Sync`
impl rests solely on the documented single-thread discipline. The loom
scaffold (alloc-core tests/loom.rs) is the pattern alloc-mt will
replace this with in S2.

**Enforcement finding (2026-12-16):** installing `GlobalStAlloc` routes
EVERY process allocation — including the cargo test harness running
tests on parallel threads — through the unsynchronized heap. Running the
st_basic suite under a parallel harness produced registry corruption
(spans idx30/idx31 raced; diagnostic panic fired with full values — the
guard added in the O(1) change worked as designed). Contract: builds
with `global-st`/`global` must run tests with `--test-threads=1`, or the
crate's own tests must avoid the global wrapper (they use StaticBase
directly and are exempt). alloc-mt (S2) removes the limitation
structurally.

## Verification log

| date | tier | scope | result |
|---|---|---|---|
| 2026-12-15 | unit | st_basic (7 tests, all features) | green |
| 2026-12-15 | replay | determinism (2 formulations) | green |
| 2026-12-15 | wasm | st suite under wasmtime/wasip1 | green (9 tests) |
| 2026-12-15 | miri | st_basic (7/7, all engine paths) | **green** (`-Zmiri-ignore-leaks` for the intentional fixture backings) |
| 2026-12-16 | miri | st_basic post-MetaVec/bump refactor | **caught: `swap_remove(last)` issued copy_nonoverlapping with identical ranges (UB by contract)** — fixed by skipping the tail move; re-run in progress |
| 2026-12-15 | miri | st_replay | **NOT CLAIMED** — interpretation cost on the 2 MiB zeroed backings does not converge (hours for 8 ops); native determinism tests cover the property, st_basic miri covers every engine path |
| 2026-12-16 | kani | K6 chain coverage (permutation + termination, cs ∈ {8,16}) | **VERIFICATION SUCCESSFUL** (0.67.0) |
| 2026-12-19 | refactor | **ADR-0013 landed** (`08504d9`): heads[sid]/used[sid] heap-side truth; seam shrunk to 4 fns | four latent defects fixed (meta used_slots unmaintained; available push-only; dead-sid meta stamping; dedicated flag never true) — all divergent-metadata class |
| 2026-12-19 | kani | K1–K7 incl. new K7 heap-side pop/push balance | **VERIFICATION SUCCESSFUL** (0.67.0) |
| 2026-12-19 | unit | st_basic 12 (incl. available-consumed + remote-partial-free regressions), workspace 48/48 | green; clippy pedantic clean |
| 2026-12-19 | miri | ADR-0013 engine (post-`08504d9`) | **green** per-test protocol (10/10 st_basic; see the per-test row above)
| 2026-12-20 | defect | **#7**: sync gate tracked only super-page counts + alloc synced pre-alloc → dedicated regions never registered; silent leak on early foreign free | fixed (`2eec5a7`): gate tracks both inventories; post-alloc sync |
| 2026-12-21 | defect | **#8**: global-st bench segfault | root cause 2026-12-22: a span double-listed as current+available retired via one list → sid recycled with a stale entry → stale entry resolved to the NEW span under the WRONG class (608,844 heals/run masked it); fixed (`67213ed`): never list current spans, retire purges all lists; defenses kept: CHAIN-CORRUPT guard, span/class coherence |
| 2026-12-22 | miri | def #8 fix + shadow/mmap lib tests | **green** (partial-munmap modeling exempted with justification: legal POSIX, miri cannot model it) |
| 2026-12-19 | miri | **per-test protocol adopted**: one fresh interpreter process per test (`--exact`), `--test-threads=1`, st_replay still excluded (documented non-convergence) | suite-in-one-process stalls from test 3+ — per-test fixture backings accumulate in miri's intptr cache and interpretation cost grows superlinearly (class_separation: >80 min in-suite, 11 min fresh, 0.4 s after warm cache); 10/10 with the fix below |
| 2026-12-19 | miri | `remote_partial_free_keeps_live_blocks_usable` | **caught: strict-provenance violation in the TEST's chain builder** — `(addr as *mut usize).write_unaligned` writes through an integer (no provenance); the ENGINE is clean (it re-derives provenance from the registry `base_ptr` via `with_addr` when walking the chain); test now writes through each block's own pointer. miri's second engine-layer catch of the day (rng sum overflow in alloc-bench was the first) |
