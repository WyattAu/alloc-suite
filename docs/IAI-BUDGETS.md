# IAI-BUDGETS — deterministic instruction-count gate

Status: ACTIVE (2027-01-02) · Harness: `crates/alloc-st/benches/iai.rs` ·
Runner pin: `iai-callgrind = "=0.16.1"` (matches rust-kit's
`iai-callgrind-runner` 0.16.1) · Gate: `.github/workflows/ci.yml`
`quality` (`iai: true`, ADR-0022).

Instruction counts do not vary with co-tenant load, so this is the perf
gate that works during build storms (survey III #23). The ns/op suite
remains the product measurement; iai catches hot-path regressions.

## How it runs

```sh
# local (requires valgrind + iai-callgrind-runner 0.16.1)
cargo bench -p alloc-st --bench iai
# script wrapper: saves/compares the `iai-budget` baseline, writes results/iai-out.txt
scripts/iai-budgets.sh
```

The bench target must stay declared as:

```toml
[[bench]]
name = "iai"
harness = false
```

Without `harness = false`, Cargo's libtest harness reports `running 0
tests` and the gate silently measures nothing. The crate version must
match the runner exactly (`=0.16.1`); iai-callgrind refuses to run on a
version mismatch.

## Baseline (2027-01-02, commit with the harness fix)

Measured on wyattdeskacercachy (i5-9400F), release profile, runner
0.16.1, `warm:engine()` fixture (16 B layout, warm freelist):

| benchmark | Instructions | L1 Hits | LL Hits | RAM Hits | Est. Cycles |
|---|---:|---:|---:|---:|---:|
| `engine_hot_paths::bench_alloc16` | 11,564 | 14,745 | 1,025 | 2 | 19,940 |
| `engine_hot_paths::bench_alloc_free16` | 12,502 | 15,867 | 1,060 | 3 | 21,272 |

`iai-callgrind` fails on >5% growth against the saved baseline by default.
Update this table with a dated row whenever the hot path changes and the
baseline is intentionally re-saved.
