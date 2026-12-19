//! Min-of-N interleaved suite runner.
//!
//! Round 0 is an unmeasured warmup (first-touch page faults and allocator
//! lazy-init must not enter any statistic). Rounds 1..=N run every selected
//! workload back-to-back, so thermal or clock drift cannot order results.
//! The per-workload statistic is the **minimum per-op time** across measured
//! rounds: scheduler and OS jitter only ever add time, so the minimum is
//! the robust estimator of the allocator's steady-state cost.

use crate::workloads::{RunCtx, Status, Workload, SUITE};

/// Harness configuration.
#[derive(Debug, Clone)]
pub struct BenchConfig {
    /// Measured rounds (warmup excluded). Minimum 1.
    pub rounds: u32,
    /// Fixed op budget per workload per round.
    pub ops: u64,
    /// Root seed for the frozen schedule.
    pub seed: u64,
    /// Skip `mt_only` workloads (single-host ST passes).
    pub st_only: bool,
    /// Run only these workload names (empty = all eligible).
    pub only: Vec<String>,
}

impl Default for BenchConfig {
    fn default() -> Self {
        Self {
            rounds: 9,
            ops: 1_000_000,
            seed: 0xDA7A_B1A5,
            st_only: false,
            only: Vec::new(),
        }
    }
}

/// Result for one workload.
#[derive(Debug, Clone)]
pub struct WorkloadResult {
    /// Registry name.
    pub name: &'static str,
    /// Minimum per-op nanoseconds across measured rounds.
    pub per_op_ns_min: f64,
    /// Maximum per-op nanoseconds (spread indicator, reported not gated).
    pub per_op_ns_max: f64,
    /// Measured rounds contributing the statistic.
    pub rounds: u32,
    /// Ops executed in the min round.
    pub ops: u64,
}

/// Full suite result, plus what was deliberately not run.
#[derive(Debug, Clone)]
pub struct SuiteResult {
    /// Measured workloads.
    pub results: Vec<WorkloadResult>,
    /// Selected-but-skipped workloads with the reason.
    pub skipped: Vec<(String, String)>,
    /// Config the run used (for record provenance).
    pub config: BenchConfig,
}

/// Select eligible workloads per config (Todo rows are never run; their
/// names land in `skipped` with their TODO note, keeping the report honest).
#[must_use]
pub fn select(cfg: &BenchConfig) -> (Vec<&'static Workload>, Vec<(String, String)>) {
    let mut chosen: Vec<&'static Workload> = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();
    for w in SUITE {
        let wanted = cfg.only.is_empty() || cfg.only.iter().any(|n| n == w.name);
        if !wanted {
            continue;
        }
        match w.status {
            Status::Ready => {
                if w.mt_only && cfg.st_only {
                    skipped.push((w.name.to_string(), "skipped: --st-only".to_string()));
                } else {
                    chosen.push(w);
                }
            }
            Status::Todo(note) => {
                skipped.push((w.name.to_string(), format!("todo: {note}")));
            }
        }
    }
    (chosen, skipped)
}

/// Execute the suite per config. Never fails; partial results are reported.
#[must_use]
pub fn run(cfg: &BenchConfig) -> SuiteResult {
    let (chosen, skipped) = select(cfg);
    let measured = cfg.rounds.max(1);
    // Per-workload accumulators, mutated through zipped iterators —
    // no indexing anywhere (workspace `indexing_slicing = "deny"`).
    let mut stats: Vec<(f64, f64, u64)> = chosen.iter().map(|_| (f64::INFINITY, 0.0, 0)).collect();

    let mut prev_threads: u32 = 0;
    for round in 0..=measured {
        if round == 0 {
            eprintln!("alloc-bench: warmup round");
        } else {
            eprintln!("alloc-bench: round {round}/{measured}");
        }
        for (w, entry) in chosen.iter().zip(stats.iter_mut()) {
            // v3 amendment: settle after thread-count transitions — a
            // single-threaded workload timed right after a 4-thread one
            // inherits teardown noise (observed +8..13% on churn_st in the
            // v2 MT pass). 200 ms is well under round cost, well over
            // teardown time.
            if w.threads < prev_threads {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            prev_threads = w.threads;
            let ctx = RunCtx {
                ops: cfg.ops,
                seed: cfg.seed,
                threads: w.threads,
            };
            let t0 = std::time::Instant::now();
            let ops = (w.run)(&ctx);
            let dt = t0.elapsed().as_nanos();
            if round == 0 {
                continue; // warmup never enters statistics
            }
            #[allow(clippy::cast_precision_loss)] // timing math, not money
            let per_op = dt as f64 / ops.max(1) as f64;
            let (min, max, ops_at_min) = entry;
            if per_op < *min {
                *min = per_op;
                *ops_at_min = ops;
            }
            *max = (*max).max(per_op);
        }
    }

    let results = chosen
        .iter()
        .zip(stats.iter())
        .map(|(w, (min, max, ops_at_min))| WorkloadResult {
            name: w.name,
            per_op_ns_min: *min,
            per_op_ns_max: *max,
            rounds: measured,
            ops: *ops_at_min,
        })
        .collect();
    SuiteResult {
        results,
        skipped,
        config: cfg.clone(),
    }
}
