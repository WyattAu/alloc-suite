//! Output formats: bench-hub iai text lines and a human table.

use std::fmt::Write;

use crate::runner::SuiteResult;

/// Peak resident set size (`VmHWM`, KiB) for the whole process — Linux
/// only, coarse (process-lifetime high-water mark, not per-workload).
/// The first counter of the S1.02 batch; per-workload isolation arrives
/// with child-process runners.
#[cfg(target_os = "linux")]
fn vm_hwm_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb);
        }
    }
    None
}

/// bench-hub iai text form: one `bench metric value` line per measurement.
/// Metric `per_op_ns` (unit `ns` in bench-hub) is the gate metric; lower
/// is better and bench-hub's noise floor decides regressions.
#[must_use]
pub fn iai_lines(res: &SuiteResult) -> Vec<String> {
    let mut lines = Vec::new();
    for r in &res.results {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // display rounding
        let ns = r.per_op_ns_min.round() as u64;
        lines.push(format!("{} per_op_ns {}", r.name, ns));
    }
    #[cfg(target_os = "linux")]
    if let Some(kb) = vm_hwm_kb() {
        lines.push(format!("suite_peak_rss_kb peak_rss_kb {kb}"));
    }
    lines
}

/// Human-readable table with spread and provenance.
#[must_use]
pub fn human_table(res: &SuiteResult) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{:<14} {:>12} {:>12} {:>8} {:>12}",
        "workload", "min ns/op", "max ns/op", "rounds", "ops"
    );
    for r in &res.results {
        #[allow(clippy::cast_precision_loss)] // display rounding
        let min = format!("{:.0}", r.per_op_ns_min);
        #[allow(clippy::cast_precision_loss)] // display rounding
        let max = format!("{:.0}", r.per_op_ns_max);
        let _ = writeln!(
            out,
            "{:<14} {:>12} {:>12} {:>8} {:>12}",
            r.name, min, max, r.rounds, r.ops
        );
    }
    if !res.skipped.is_empty() {
        out.push_str("\nnot run:\n");
        for (name, why) in &res.skipped {
            let _ = writeln!(out, "  {name:<14} {why}");
        }
    }
    let _ = writeln!(
        out,
        "\nconfig: rounds={} ops={} seed={:#x} st_only={}",
        res.config.rounds, res.config.ops, res.config.seed, res.config.st_only
    );
    #[cfg(feature = "global-st")]
    {
        // SAFETY: the CLI is single-threaded at this point (all workers joined).
        #[allow(unsafe_code)]
        let (sps, spans) = unsafe { alloc_st::GlobalStAlloc::stats() };
        // engine self-heal events (span/class cross-listings, chain
        // corruption): 0 is the healthy value; anything else names a
        // defect the allocator survived (defect #8 class)
        let heal = alloc_st::DIAG_ALLOC_HEAL.load(std::sync::atomic::Ordering::Relaxed);
        let mismatch =
            alloc_st::DIAG_META_CLASS_MISMATCH.load(std::sync::atomic::Ordering::Relaxed);
        let last_sid = alloc_st::DIAG_SID.load(std::sync::atomic::Ordering::Relaxed);
        let last_req = alloc_st::DIAG_HEAD.load(std::sync::atomic::Ordering::Relaxed);
        let last_real = alloc_st::DIAG_CS.load(std::sync::atomic::Ordering::Relaxed);
        let _ = writeln!(
            out,
            "heap: superpages={sps} spans={spans} alloc-heals={heal} meta-class-mismatch={mismatch} last(sid={last_sid} requested={last_req} real={last_real})"
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{human_table, iai_lines};
    use crate::runner::{run, BenchConfig};

    #[test]
    fn iai_lines_are_wellformed() {
        let cfg = BenchConfig {
            rounds: 1,
            ops: 2_000,
            ..BenchConfig::default()
        };
        let res = run(&cfg);
        let lines = iai_lines(&res);
        assert!(lines.len() > 1, "expected measured rows");
        for l in &lines {
            let parts: Vec<&str> = l.split(' ').collect();
            assert_eq!(parts.len(), 3, "iai line must be bench metric value: {l}");
            assert!(
                matches!(parts.get(1), Some(&"per_op_ns" | &"peak_rss_kb")),
                "known metric: {l}"
            );
            assert!(
                parts.last().and_then(|v| v.parse::<u64>().ok()).is_some(),
                "value must parse: {l}"
            );
        }
    }

    #[test]
    fn table_mentions_config_and_skips() {
        let cfg = BenchConfig {
            rounds: 1,
            ops: 2_000,
            st_only: true,
            ..BenchConfig::default()
        };
        let res = run(&cfg);
        let t = human_table(&res);
        assert!(t.contains("st_only=true"));
        assert!(t.contains("larson_t2"), "skipped MT rows must be listed");
    }
}
