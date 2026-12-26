# alloc-suite — 5-year roadmap: replacing the general-purpose allocator ecosystem

Status: FINAL v3 (2026-12-15, post-audit) · Repo: WyattAu/alloc-suite (private, main @ 9e5c072) · alloc-kit adopts the suite at 1.0 (S5.12)
Cadence: 2-week sprints, 22/year, 110 sprints total. Model: 1 operator + agent fleet; clawdius evolve loops per phase; hosting01 (32t/39G) for long builds/soaks.
Hardware budget: none (operator decision). All claims bounded by workstation + hosting01; unownable axes ship labelled build-only (§9).

## 0. Premise and honesty block

- "Replace" = meet-or-exceed on a pre-registered suite + equal/better correctness-security posture + adoptable API, evidenced by published raw data.
- 2024–2026 evidence: per-axis surpassing is real (Exgen +1.03× mimalloc ST geomean; NUMAlloc +15.7% NUMA; rimalloc beats mimalloc 3.3.2 on its own suite — self-reported; sefer-alloc parity at T≥2). No one wins everything; neither do we.
- Every phase ends in a promotion gate. Fail = recorded ADR pivot, not schedule slip (§7).
- Rigor is the product: the methodology in §11 is already proven in-house at micro-scale by omni-heap (deterministic allocator, model tests, Lean layout theorems at `os-core/proofs/Proofs.lean`). alloc-suite scales that pattern up.
- Audit 2026-12-15 (final): all dogfood paths verified in-tree; two corrections applied (rust-kit ref → engineering-standards `CI-CORE.md`, which is the canon actually present; omni-heap proofs path → workspace root, not crate dir); lol_alloc MT capability upgraded from inference to verified (docs.rs 0.4.1: only thread-safe form is `LockedAllocator`, a global spinlock).

## 1. Crate map and dogfood substrate

| Crate | Replaces | Dogfooded from the estate (verified 2026-12-15) |
|---|---|---|
| `alloc-core` | substrate for talc/rlsf/linked-list-allocator/good_memory_allocator/embedded-alloc/slab_allocator_rs | omni-heap invariant-table discipline (each invariant = model test, Lean theorem where cheap — theorems live at `os-core/proofs/Proofs.lean`, workspace-root pattern we mirror); os-core repo shape (REQUIREMENTS/THREAT-MODEL/proofs/fuzz/spikes) as scaffold model; ds-kit loom mandate |
| `alloc-bench` | ad-hoc "my benchmark" methodology | **bench-kit** (deterministic fixtures), **bench-hub** (estate.data result store + noise-floor regression gate, nonzero exit), **conformance-kit** (independent-reference differential pattern) |
| `alloc-st` | dlmalloc(-rs), smalloc, ST-Exgen claims | omni-heap determinism doctrine (same op sequence = same addresses); trade-tester replay as consumer |
| `alloc-mt` | mimalloc(-rs), jemalloc(tikv-jemallocator), tcmalloc(-rs), snmalloc(-rs), rpmalloc(-rs), ferroc, sefer-alloc, rimalloc, rsmalloc, rsbmalloc, rulloc | ds-kit lock-free loom models; **chaos-kit** seeded CPU-starvation/latency schedules |
| `alloc-numa` | tcmalloc hugecache axis; NUMAlloc axis (build-only, no HW) | — |
| `alloc-secure` | hardened_malloc(-rs), isoalloc, compatmalloc hardening, scudo | exploit-primitive corpus; chaos-kit for adversarial schedules |
| `alloc-c` | hardened_malloc deployments, compatmalloc interposer, ferroc c-override | fuzz/ excluded workspace (alloc-kit layout precedent) |
| `alloc-arena` | bumpalo, typed-arena, blink-alloc | ds-kit seeded arenas — ADR-0001 will decide wrapper vs deferral (§4) |
| `alloc-wasm` | lol_alloc, talc-on-wasm | executor-kit `docs/wasm-estate.md` lane doctrine; alloc-kit's wasmtime wasm-test CI pattern |
| `alloc-prof` | jeprof/gperftools gap, stats_alloc/peak_alloc/alloc-metrics/mod-alloc | alloc-kit *.budget (M-5/M-6) gates; bench-hub records |
| `alloc-kit` (exists) | stays the counting/budget layer; **adopts alloc-suite cores at S5.11+** | provides *.budget telemetry and Budget guards as the suite's first dependent |

Support: clawdius-core `datafmt` (save/load, kind-validated envelopes) for all persisted bench/soak state; atomic-write-kit for evidence chains; OmniLean-template for proof CI.

## 2. Year 1 — Measurement + ST core (S1.01–S1.22)

### Phase 0: measure before claiming (S1.01–S1.08) — cheaper than v1: bench-hub/bench-kit/conformance-kit already exist

| Sprint | Deliverable | Gate |
|---|---|---|
| 1.01 | `alloc-bench` workload definitions: port mimalloc-bench (barnes-hut, cfrac, espresso, larson, lean, xmalloc, mstress, sh6/sh8; cache-thrash/scratch flagged MT-only); storage + comparison = bench-hub records; host pinning doc (governor, THP, NUMA policy); min-of-N interleaved runner | bench-hub noise floor <±3% run-to-run on 2 hosts |
| 1.02 | Rust-specific workloads: serde churn, simd-json, tokio spawn storm, `Vec<Vec<u8>>` matrix, regex control; perf counters (TLB, cache, lock) harness feeding bench-hub | counters green on workstation + hosting01 |
| 1.03 | `alloc-core` v0: `BaseAlloc` trait, const size-class tables, O(1) ptr→span metadata via aligned super-pages, no_std; **invariant table from day one** (omni-heap style) | builds x86_64 + wasm32-unknown-unknown + wasm32-wasip1 (tests under wasmtime) |
| 1.04 | Correctness rig: miri + loom + kani (estate posture already cfg-gates kani) in CI; **conformance-kit differential fixtures** with glibc/mimalloc as independent references | 10k fuzz cases clean; differential fixtures pass |
| 1.05 | alloc-kit counters compose (M-5/M-6 budgets) over alloc-core | alloc-kit tests green atop core |
| 1.06 | Baseline corpus: glibc, mimalloc 3.x, jemalloc 5.3, snmalloc, rpmalloc, tcmalloc, dlmalloc-rs, talc, lol_alloc, sefer-alloc, rimalloc, smmalloc — all hosts/suites → bench-hub records, raw data published | deltas vs authors' claims noted |
| 1.07 | CI: tier-A gates per engineering-standards `CI-CORE.md` (the canon actually in-tree, incl. ci-audit-exceptions), penthera scan, nightly job for unstable-feature experiments | CI-CORE contract green |
| 1.08 | Buffer + alloc-bench v1 | **G0: reproducible ±3% (bench-hub noise floor); baselines irreplaceable** |

### Phase 1: `alloc-st` (S1.09–S1.16)

| Sprint | Deliverable | Gate |
|---|---|---|
| 1.09 | Bump-first small-object path, classes ≤1 KiB, per-class free list, zero atomics | 16–256 B churn ≥ glibc |
| 1.10 | Localized free lists + delayed coalescing; segregated large-object path | larson-ST ≥ mimalloc-ST |
| 1.11 | In-place grow/shrink, alloc_zeroed, alignment fast paths; kani proofs of Layout-arithmetic totality (overflow on size+align) | realloc suite ≥ mimalloc |
| 1.12 | Typed fast paths: const class resolution, `TypedSlab<T>`, Box/Vec aliases; per-call-constant teardown | 16 B churn ≥ mimalloc-ST |
| 1.13 | Deterministic mode: fixed-seed slot selection, class-cyclic rotation; trade-tester replay wired | 2 runs bit-identical; ≤10% overhead |
| 1.14 | clawdius evolve on hot path (mutator llm, sandbox, evaluator bench+miri) | ≥5% hot-path gain or recorded negative |
| 1.15 | Tuning: prefetch, branch layout, cache-line discipline, purge policy | vectorized benches ≥ baseline |
| 1.16 | Buffer + alloc-st v0.9 | **G1: ≥1.05× mimalloc geomean ST (2 hosts), RSS ±10%, fuzz/miri/kani clean** |

Y1 remainder (S1.17–S1.22): contingency, 30-day G1 soak, SPEC-CORE spec for alloc-core, ADR-0001 (arena vs ds-kit), ADR-0002 (size-class table).

## 3. Year 2 — MT scaling + arena track (S2.01–S2.22)

### Phase 2a: `alloc-mt` (S2.01–S2.10)

| Sprint | Deliverable | Gate |
|---|---|---|
| 2.01 | Thread-local heaps: TLS registration, heap pool; migration penalty harness with **chaos-kit CPU-starvation schedules** (T2 dirty-machine discipline) | xthread parity with ST |
| 2.02 | Remote free v1: owner-queue (mimalloc-style atomic list) | larson T=4 ≥ mimalloc |
| 2.03 | Remote free v2: message-queue (snmalloc-style); head-to-head | winner by geomean + p99.9 |
| 2.04 | rseq per-CPU caches (Linux), graceful fallback | cache-thrash ≥5% improvement |
| 2.05 | Background maintenance: purge, coalesce, deadline-driven | p99.9 ≤ mimalloc+5% |
| 2.06 | Scaling campaign T∈{2,4,16,32} on hosting01; chaos-kit seeded preemption/oversubscription | ≥90% efficiency to 16t |
| 2.07 | Lock-free audit: ds-kit-mandate loom models on remote-free paths, TSAN gates, ABA review | loom clean; audit doc |
| 2.08 | clawdius evolve on remote-free path | ≥5% or negative recorded |
| 2.09 | Buffer + alloc-mt v0.9 | **G2: ≥1.05× mimalloc geomean MT, T∈{2,4,16,32}** |
| 2.10 | 30-day soak: estate uring-kit service on alloc-mt; RSS/frag telemetry → alloc-kit budgets + watchdog (systemd timer, Telegram alert) | zero drift, zero regressions |

### Phase 2b: `alloc-arena` (S2.11–S2.14)

| Sprint | Deliverable | Gate |
|---|---|---|
| 2.11 | Bump core: chunk recycling, O(1) reset, lifetime-token API | arena microbench ≥1.0× bumpalo |
| 2.12 | Typed arena: per-T slabs, scope-drop lists | miri drop-correctness clean |
| 2.13 | Arena↔core spill integration | mixed workload ≥ bumpalo |
| 2.14 | alloc-arena v0.9 | **G2b: ≥1.0× bumpalo + O(1) reset proof** |

Y2 remainder (S2.15–S2.22): contingency, trade-tester replay soak, ADR-0003 (remote-free design).

## 4. Year 3 — Memory discipline + wasm (S3.01–S3.22)

### Phase 3a: `alloc-numa` (S3.01–S3.08) — hugepages validated on hosting01; NUMA build-only

| Sprint | Deliverable | Gate |
|---|---|---|
| 3.01 | Hugepage-aware spans: 2 MiB super-spans, THP=madvise interop | malloc-large TLB misses ↓ |
| 3.02 | Huge-cache + release policies | big-heap RSS ≤ tcmalloc (≤32G heaps) |
| 3.03 | Deadline-driven decommit + hysteresis; RSS budgets | p99.9 unaffected while RSS ↓ |
| 3.04 | Fragmentation soak rig: redis-like + fleet long-runners, 30-day telemetry (atomic-write-kit evidence chains; state in clawdius-core datafmt envelopes) | 30-day soak stable |
| 3.05 | NUMA v1: node-local pools, origin-aware free — **build-only label** (§9) | compiles + unit tests; no perf claim |
| 3.06 | clawdius evolve on span management | ≥5% or negative |
| 3.07 | Buffer + data publication | **G3a: RSS ≤ mimalloc equalized; TLB ≤ mimalloc/2 big-heap; soak stable** |
| 3.08 | alloc-numa v0.9 | published raw data |

### Phase 3b: `alloc-wasm` (S3.09–S3.16)

| Sprint | Deliverable | Gate |
|---|---|---|
| 3.09 | wasm32-unknown-unknown + wasip1 builds; Memory.grow strategy vs lol_alloc | ST wasm ≥1.3× lol_alloc |
| 3.10 | MT-wasm: threads-proposal sharding, wait-free remote-free adaptation | functional MT (first mover) |
| 3.11 | wasmtime + browser (V8) bench harness (alloc-kit wasmtime CI precedent) | MT-wasm ≥ talc-spinlock **and** lol_alloc `LockedAllocator` (its only MT form — verified) at T=4 wasm |
| 3.12 | wasip2 probe; no_std static base (ferroc base-static analog) | embedded demo on qemu |
| 3.13 | alloc-wasm v0.5 | **G3b: ST ≥1.3× lol_alloc; MT functional** |
| 3.14–3.16 | contingency: browser CI matrix, .wasm size audit (<20 KiB delta goal), docs |

Y3 remainder (S3.17–S3.22): contingency, cross-track soak, ADR-0004 (decommit policy), ADR-0005 (hugepage scheme).

## 5. Year 4 — Hardening + C interop (S4.01–S4.22)

### Phase 4a: `alloc-secure` (S4.01–S4.10)

| Sprint | Deliverable | Gate |
|---|---|---|
| 4.01 | Policy trait stack: Quarantine, GuardPage, Canary, ZeroOnFree, SlotRandomize, DelayFree — composable over alloc-mt | composition matrix tests green |
| 4.02 | Quarantine ring budgets + eviction; out-of-band double-free metadata | UAF/double-free kills |
| 4.03 | Guard pages (mprotect), per-class configs | overflow-adjacent kills |
| 4.04 | MPK/pkey quarantine domain (x86_64 Linux, runtime-detected) | guard cost ↓ vs mprotect path |
| 4.05 | Overhead table fast/basic/full | basic ≤10%, full ≤30% |
| 4.06 | Exploit-primitive corpus (UAF, overflow, double-free, grooming) | full-hardened kills 100% |
| 4.07 | MTE aarch64: **build-only** (§9) | compiles; tagged paths unit-tested on x86 via emulation seams |
| 4.08 | Fuzz-mode: deterministic+hardened combo | libfuzzer repro address-stable |
| 4.09 | clawdius evolve on free-path checks | ≥ hardened_malloc throughput on suite |
| 4.10 | alloc-secure v1 | **G4: hardened_malloc-class protection ≤30% overhead, faster than hardened_malloc** |

### Phase 4b: `alloc-c` (S4.11–S4.16)

| Sprint | Deliverable | Gate |
|---|---|---|
| 4.11 | C ABI shim + aligned + malloc_usable_size; cbindgen header | glibc-conformance subset green |
| 4.12 | LD_PRELOAD interposer + operator new/delete | interpose verification harness |
| 4.13 | valgrind-friendly mode; fork-safety + signal-safety documented (compatmalloc honesty precedent); Layout edge-case property tests (usize::MAX, align>size) | valgrind clean on corpus |
| 4.14 | Drop-in campaign: 3 C/C++ targets swap hardened_malloc → alloc-secure+alloc-c | equal kill-list, better throughput |
| 4.15 | Buffer | **G4b: drop-in parity on 3 external targets** |
| 4.16 | alloc-c v1 | published |

Y4 remainder (S4.17–S4.22): contingency, unsafe-surface audit (budget report), penthera full scan, ADR-0006 (policy stack).

## 6. Year 5 — Breadth, tooling, adoption, 1.0s (S5.01–S5.22)

### Phase 5a: breadth + profiling (S5.01–S5.07)

| Sprint | Deliverable | Gate |
|---|---|---|
| 5.01 | Windows backend (VirtualAlloc2, MEM_RESET/UNDO), macOS (MADV_FREE_REUSABLE) | 3-platform CI green |
| 5.02 | Android/tunables/cgroup quota awareness (rsbmalloc's known gap) | container quota test |
| 5.03 | alloc-prof: sampled heap profiling, pprof output | flamegraph from live estate service |
| 5.04 | massif/valgrind interop | massif parses our heap |
| 5.05 | Tuning guide + jemalloc-knob parity subset | documented knobs table |
| 5.06–5.07 | 90-day fleet soak: trade-tester + uring-kit services on alloc-mt; telemetry → alloc-kit budgets, watchdog + Telegram | no regressions; dashboards live |

### Phase 5b: replacement claims + adoption + 1.0s (S5.08–S5.22)

| Sprint | Deliverable | Gate |
|---|---|---|
| 5.08 | Replication campaign: suites + raw data published; external replication invited | ≥1 external attempt |
| 5.09 | Structured security audit; gitleaks/trivy; unsafe-surface minimization report | findings triaged/fixed |
| 5.10 | Lean proofs via OmniLean-template (kernel-checked theorems as CI gates): layout arithmetic, class exhaustiveness, free-list no-double-add, bump bounds, O(1) metadata | theorem set green in CI |
| 5.11 | 1.0 releases: alloc-st, alloc-mt, alloc-secure, alloc-c, alloc-arena, alloc-wasm | semver-stable APIs |
| 5.12 | **alloc-kit adoption**: counting/budget allocator re-based on alloc-mt/alloc-st cores; *.budget gates keep semantics; alloc-kit dependents migrate behind its existing API | alloc-kit test suite green on suite cores |
| 5.13 | Replacement matrix published (§8) with evidence links | every claim carries data |
| 5.14–5.22 | Maintenance cadence; per-release 30-day soaks; roadmap v2 (CXL, io_uring-cooperative malloc, hugepage compaction v2) | v2 approved |

## 7. Gates and kill/pivot protocol

| Gate | Claim unlocked | Pivot on fail |
|---|---|---|
| G0 | bench trustworthy | **STAMPED 2026-12-16** (CAMPAIGN-G0.md: ws ST 0.00% @ 1.17% canary; host01 MT 0.00–2.2%) |
| G1 | alloc-st beats mimalloc ST | merge ST into MT as its fast path |
| G2 | alloc-mt beats mimalloc MT | re-scope MT as parity+determinism product |
| G2b | arena parity | descope to internal use (ds-kit wrapper) |
| G3a | memory discipline | hugepage axis research-only |
| G3b | wasm lane | ST-wasm only (still beats lol_alloc) |
| G4 | security parity | basic tier only, documented honestly |
| G4b | C interop | LD_PRELOAD experimental |
| Final | replacement matrix | partial matrix with honest gaps |

Every pivot: ADR + plan-ledger entry (task | status | evidence | next).

## 8. Replacement matrix (end-state targets)

| Incumbent | Ours | Evidence required |
|---|---|---|
| mimalloc / mimalloc-rs | alloc-mt | G2 + RSS ±5% equalized + 3 estate services |
| jemalloc / tikv-jemallocator | alloc-mt + alloc-prof | ≥1.15× geomean + profiling parity subset |
| tcmalloc / tcmalloc-rs | alloc-mt + alloc-numa | G3a + sampled profiling parity (≤32G heaps) |
| snmalloc / snmalloc-rs | alloc-mt (message-queue remote free) | ≥ snmalloc at 32t (hosting01 bound; 64t claim dropped, no HW) |
| rpmalloc / rpmalloc-rs | alloc-mt | ≥ rpmalloc game-loop benches |
| dlmalloc / dlmalloc-rs | alloc-st | ≥1.9× geomean ST (Exgen headroom) |
| hardened_malloc-rs | alloc-secure full | G4 kill-list parity, ≤30% overhead, faster |
| compatmalloc | alloc-c + alloc-secure | G4b drop-in, same kill list |
| isoalloc | alloc-secure | isolation parity + faster |
| smalloc (smmalloc) | alloc-st | ≥ their bench-allocators suite (replicated) |
| ferroc | alloc-mt | stable-Rust (their blocker), perf ≥, no_std base parity |
| sefer-alloc / rimalloc / rsmalloc / rsbmalloc / rulloc | alloc-st/alloc-mt | ≥ each on their own suite (replication) |
| talc / rlsf / linked-list-allocator / good_memory_allocator / embedded-alloc / slab_allocator_rs | alloc-core + static base | footprint ≤ +10%, O(1) proofs, embedded bench |
| bumpalo / typed-arena / blink-alloc | alloc-arena | G2b + drop fuzz |
| lol_alloc | alloc-wasm | G3b ST ≥1.3× (their FreeListAllocator is O(free-list-len), non-thread-safe; MT is LockedAllocator spinlock) |
| stats_alloc / peak_alloc / alloc-metrics / mod-alloc | alloc-kit + alloc-prof | superset counters, budget gates |

## 9. Claim bounds (hardware-free — no rentals)

Own: workstation (x86_64), hosting01 (32t/39G, ≤32G heaps). Therefore:
- MT claims bounded at **32 threads**; the 64-thread snmalloc comparison is dropped from the matrix.
- NUMA axis: **build-only** label forever unless hardware appears.
- MTE: build-only; MPK/pkey validated on workstation x86_64.
- Big-heap (>32G) claims: not made. Hugepage/TLB claims bounded to ≤32G working sets.
- Every build-only claim carries the io-lanes label rule; no unlabelled claims ship.

## 10. Cross-cutting cadence

- Validation ladder per estate standards; sys-check green; shared dedup CARGO_TARGET_DIR; never /tmp.
- Both wasm targets built in CI from S1.03; wasmtime test runs (alloc-kit precedent); build-only claims labelled.
- clawdius evolve once per phase on hottest path; negatives recorded.
- gitleaks/trivy + penthera per RC; unsafe-surface budget tracked in CI (count + justification per block).
- Pre-registration before every bench campaign (instrument → data → canary → pre-registration gates, ml-experiments discipline); champion + win/loss ledger per sefer-alloc precedent.
- Long work in a plan ledger; cross-session handoffs via unified-memory; soaks under systemd watchdogs with Telegram alerts.
- SPEC-CORE spec per crate at v0.5; ADR per pivot and per data-structure choice; DOC-STYLE + PRESENT for all docs; AGENTSPEAK for reports.
- **Lean runs only on hosting01** (fleet rule 2026-12-15: the workstation janitor kills lean processes on sight). All proof builds (`lake build` for I8/I2 theorems, OmniLean-template checks) execute there via `nix develop -c lake build`; local runs are forbidden, not merely discouraged.

## 11. Rigor and robustness methodology (the core of this program)

**Architecture first**: safe core, audited seams. ~95% of allocator intelligence (class computation, metadata arithmetic, policy state machines) lives in safe Rust; `unsafe` only at three seam classes — (a) the `GlobalAlloc` impl, (b) OS mmap/mprotect seams, (c) TLS access. Every unsafe block counted, justified, and covered by miri+loom+kani. The sefer-alloc result proves this is feasible for a competitive allocator.

**The verification ladder** — each layer catches a failure class the others cannot:

1. **Invariant table + model tests + Lean theorems** (omni-heap pattern, day one). Catches logic drift; Lean proves the arithmetic kernel *totally* — layout overflow (`size+align` wrap) is the classic allocator CVE and is exactly the kind of claim tests can only sample but proofs close completely. Kernel-checked theorems gate CI via OmniLean-template.
2. **miri** — UB in data-structure logic (metadata alignment, pointer provenance) on valid executions that sanitizers never see because they only fire on invalid ones.
3. **loom** — exhaustive interleavings for lock-free paths (remote-free push/pop, freelist ABA). ds-kit already mandates this for lock-free members; we inherit the discipline.
4. **kani** — bounded model checking bridges loom's small models to reality: proves assertions over *all* inputs within bounds (class computation total over the whole `Layout` space, usize::MAX edges, align>size).
5. **TLA+ for policies** — decommit hysteresis, quarantine ring eviction, purge deadlines are state machines with budgets and time; no code-level tool reaches their failure classes (oscillation, livelock, boundary drift). Spec-checked before implementation, model-checked after.
6. **Differential + metamorphic testing** (conformance-kit doctrine) — competitors as independent references, neither side trusted, agreement as the gate. Metamorphic relations go further than point comparisons: permutation invariance of the live set, realloc shrink stability, determinism replay (same ops = same addresses, the omni-heap property, now at scale and load-bearing for fuzz reproducibility).
7. **chaos + soak** — chaos-kit seeded schedules (CPU starvation, latency, migration) make adversarial scheduling deterministic and reproducible; 30/90-day soaks under watchdogs catch time-exposed fragmentation and maintenance starvation that no finite test can.
8. **Measurement discipline** — the most common allocator-project failure is fooling yourself. Pre-registered suites, bench-hub noise floors with nonzero-exit regression gates, min-of-N interleaved runs, equalized decommit policies before any RSS claim, steady-state fixed-op-budget MT harnesses (criterion mis-measures MT — sefer's documented lesson), a physical-floor stub allocator to locate each benchmark's ceiling (rimalloc's honesty trick), losses published beside wins.
9. **Degradation design** — robustness is defined behavior on every environment axis: rseq/THP/MPK/MTE absent, cgroup quotas, fork, signals, OOM. Runtime-detected features with safe fallbacks; no UB on any cfg combination; fork-safety and signal-safety documented as contracts (compatmalloc's honest-limitations section is the template).
10. **Security evidence** — hardening claims gated by an exploit-primitive corpus (GrapheneOS-style), not by feature lists; unsafe-surface budget report per release; gitleaks/trivy/penthera per RC; structured audit before 1.0.

**What is provable vs tested — stated per claim**: layout arithmetic, class exhaustiveness, metadata O(1), no-double-add, bump bounds → Lean (total). Interleaving safety → loom (exhaustive within model). Policy properties → TLA+ (model-checked). Throughput/RSS/TLB → measured, pre-registered, noise-floored. Everything else is labelled a test result, not a proof.

## 12. Decision log, ADR register, next actions

### Decided (operator, 2026-12-15)

| Decision | Outcome |
|---|---|
| Home | spin-out to alloc-suite (done; alloc-kit/docs draft removed; repo private, pushed) |
| Hardware budget | none — §9 claim bounds apply, no rentals, build-only labels |
| Adoption direction | alloc-kit adopts suite cores at S5.12; until then the suite consumes alloc-kit counters (S1.05) as first dependent |
| 64-thread snmalloc claim | dropped from matrix (no 64c hardware) |

### ADR register

| ADR | Question | Status |
|---|---|---|
| ADR-0000 | G0 lock semantics: claims vs construction | **DECIDED 2026-12-15**: gates claims, not construction — alloc-core builds under lock, no numbers published until stamp |
| ADR-0001 | alloc-arena vs ds-kit seeded arenas: wrapper, deferral, or absorption | open — Y1 contingency window (S1.17–S1.22) |
| ADR-0002 | size-class table geometry | open — S1.09 (provisional table live in alloc-core v0) |
| ADR-0003 | remote-free design: owner-queue vs message-queue | open — S2.03, by head-to-head data |
| ADR-0004 | decommit policy + hysteresis constants | open — S3.03 |
| ADR-0005 | hugepage span scheme | open — S3.01 |
| ADR-0006 | hardening policy-stack shape | open — S4.01 |
| ADR-0007 | OS seam: scope, budget, lint mechanism | **DECIDED 2026-12-15**: 2-fn budget in base/mmap.rs, crate allow + root deny, miri gate S1.04 |
| ADR-0008 | tiered-host measurement doctrine | **DECIDED 2026-12-15 (ratified)**: workstation = ST-truth (3 daily attempts), host01 = MT + noise-map; G0 redefined v6; host01 ST re-enters gate if a ≤2% window emerges |
| ADR-0009 | S1.04-before-S1.09 ordering | **DECIDED 2026-12-15 (ratified)**: correctness rig precedes allocator construction; soaks start the day their subject exists (wall-clock long pole) |
| ADR-0010 | kani harness placement + bounds policy | **DECIDED 2026-12-15**: harnesses in src/verify.rs (alloc-kit pattern), bounds in header + REQUIREMENTS.md, unwind 64, placement made `pub(crate)` for harness access; kani 0.67.0 pin in CI |
| ADR-0011 | alloc-st seam budget | **DECIDED 2026-12-15**: raw seam budget; **shrunk 2026-12-17** by ADR-0013 (slot round-trip fns removed) |
| ADR-0012 | metadata self-allocation | **FOUND+FIXED 2026-12-16**: StAlloc bookkeeping Vecs re-entered the global allocator (gdb-verified re-entrancy segfault) — MetaVec over the base; old regions leak by design (bounded by heap growth) |
| ADR-0013 | span-keyed heap-side heads (S1.12) | **DECIDED 2026-12-17; IMPLEMENTED 2026-12-19** (`08504d9`): `heads[sid]`/`used[sid]` heap-side truth, meta free_head vestigial, seam shrunk to 4 fns. Landing surfaced **four latent defects, all divergent-metadata class**: (1) meta `used_slots` never maintained on local frees → remote drain could retire a span with live blocks; (2) `available` push-only — never consumed, fresh carves drained `free_spans`; (3) dead-sid reuse stamped meta with `spans.len()` instead of the reused id → dealloc resolved wrong/absent entries; (4) `SpanInfo.dedicated` never set true. All fixed with regression tests; K7 harness added; kill criterion unchanged (BASELINES v1.2 geomean ≤ 1.3× within two canary-gated windows) |
| ADR-0014 | MPMC ring signed-diff protocol | **FOUND+FIXED 2026-12-19** (`2abb983`): `MessageQueue` full/empty checks compared the Vyukov diff unsigned against `== -1` — the full diff is `1 - m·cap`, so every ring with cap > 2 livelocked when full (found by a single-threaded probe; the cap-2 loom model masked it). Signed `isize` diff check; degenerate cap-1 reports capacity 0. **Lesson: loom models must exercise boundaries at cap ≥ 4 — the model's smallness was the bug's hiding place** (model mirrored the implementation, so exhaustive proof of a wrong protocol succeeded) |
| ADR-0015 | owner-mediated dedicated frees | **IMPLEMENTED + CI-VERIFIED 2026-12-20** (`f952fd2`; full tier-A matrix green incl. miri 22m and loom-mt on the swapped-atomics paths; design 2026-12-20, coverage pass 3 finding): the dedicated slow route calls `engine.dealloc` directly from the foreign thread — single-owner-contract race (T2). Design: second chain per heap slot, layout carried in-block (16 B), owner drains both chains on alloc — zero new primitives, reuses the loom-proven chain-swap. Implementation: S2.02 (opens the sprint with the race as its first evidence) |
| G1-DECISION | kill criterion (ADR-0013) | **WINDOW 1 READ 2026-12-26**: geomean 2.47x, CI [1.42, 4.50] — pivot-indicated, pending window 2 (docs/G1-DECISION.md). Decision rule pre-registered in docs/ANALYSIS-SPEC.md |
| DEFECT-8 | global-st bench segfault | **CLOSED 2026-21** (`67213ed`): root cause = double-listing a CURRENT span in `available` → `retire_span` removed one occurrence and recycled the sid → stale list entry resolved to the NEW span under the wrong class → 608k heal cycles/run. Fix: never list current spans; retire purges every occurrence across all class lists (stale purges counted, 0 in healthy runs). Proven by heal counters (alloc-heals 608844 → 0, meta-mismatch 0), 92/92 tests, 3/3 bench runs. Permanent defenses kept: CHAIN-CORRUPT guard, span/class coherence check |

### Next actions (updated 2026-12-15, post-S1.01 session)

- **CI gate debt (filed 2026-12-19; first pass landed same day — the tier-A matrix working as designed)**: coverage **80.01% → 84.30% → 85.76%** (pass 1: failpoint sweep + 29 tests; pass 2: contention + multi-node drain + mmap-registry; pass 3: placement unit tests + dedicated-region observation hook — remote.rs 98.18%/100% region, mmap.rs 91.46%, heap.rs 93.33%; 4.2 points under the 90% gate). The failpoint suite found a REAL bug on its first run: `register_span` rolled back `spans.push` failure but not `used.push` failure after `heads.push` (heads diverged +1; the K7 oracle fired) — fixed, all-or-nothing at every step. **Pass 3 caught defect #7** (`2eec5a7`): the sync gate tracked only super-page counts, and alloc synced pre-alloc — a dedicated region created without a new super-page NEVER registered in bookkeeping, and one foreign-freed before any further owner alloc leaked silently (the observation hook's 1→0 assertion exposed it). Fixed: gate tracks both inventories; alloc runs a post-alloc sync. Recorded for S2.02: the dedicated slow route calls engine.dealloc directly from the foreign thread while the owner may be mid-alloc — single-owner-contract violation, needs owner-mediated routing (T2 blast-radius: design work, not patch).
Pass-4 remainder (line-precise): alloc-st/lib.rs 84 lines — roughly half are structurally-unreachable defensive arms under the proven K7 invariant (heads/spans cohere ⇒ get_mut always Some) plus the `const fn new` inlining artifact; the reachable remainder is ZST-dangling + per-`?` sites needing dealloc-path failpoint ordinals. mmap.rs 14: reserve()'s placement-fail sys_trim (defensively unreachable — over_page is sized from bytes) + release arms hit only under real mmap. remote.rs 2 + global.rs 2: documented-defensive / REQ-ST-005-forbidden. No threshold weakening, no coverage-exclude — the gate stays red until the debt is real-zero.
- DONE: alloc-bench v1 (9 workloads, runner, canary, bench-hub wiring); PRE-REG v5 scope split (suite v1 = 9, suite v2 = S1.02); ADR-0000; alloc-core v0 substrate (classes, super-page geometry, meta addressing, 8-variant invariant table, both wasm targets build-only).
- Nightly (autonomous): host01 `g0-st.timer` 04:00 GMT; workstation `g0-ws.timer` 04:10 local (ST + MT passes). G0 stamps when ST evidence passes canary on both hosts.
- Next session: read nightly results → if PASS, stamp G0 in CAMPAIGN-G0 + roadmap §7; alloc-core: kani wrapping of invariant assertions (S1.04 prep), then alloc-st's span carving atop the seam (S1.09 moved up per ADR-0000 while G0 evidence collects).
- S1.02 remains gated on G0 stamp for its bench-dependent half; counters infra (VmHWM, perf) may proceed as harness work (same ADR-0000 rationale).
