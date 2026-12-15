//! alloc-bench CLI: run the pre-registered suite, emit bench-hub iai text
//! and a human table. Dependency-free argument parsing (T1 tooling).

use std::process::ExitCode;

use alloc_bench::report;
use alloc_bench::runner::{run, BenchConfig};

fn main() -> ExitCode {
    match run_cli() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("alloc-bench: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> String {
    "usage: alloc-bench run [--rounds N] [--ops N] [--seed HEX] [--st-only] \
     [--workloads a,b] [--out FILE]\n       alloc-bench list"
        .to_string()
}

struct Args {
    rounds: u32,
    ops: u64,
    seed: u64,
    st_only: bool,
    only: Vec<String>,
    out: Option<String>,
    mode: Mode,
}

enum Mode {
    Run,
    List,
}

/// Hand-rolled parse; every failure is a user-facing usage error.
fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let first = it.next().ok_or_else(|| format!("no mode given\n{}", usage()))?;
    let mode = match first.as_str() {
        "run" => Mode::Run,
        "list" => Mode::List,
        _ => return Err(format!("unknown mode '{first}'\n{}", usage())),
    };
    let mut a = Args {
        rounds: 9,
        ops: 1_000_000,
        seed: 0xDA7A_B1A5,
        st_only: false,
        only: Vec::new(),
        out: None,
        mode,
    };
    while let Some(flag) = it.next() {
        let mut val_of = |name: &str| -> Result<String, String> {
            it.next().ok_or_else(|| format!("{name} needs a value\n{}", usage()))
        };
        match flag.as_str() {
            "--rounds" => {
                let v = val_of("--rounds")?;
                a.rounds = v.parse().map_err(|_| format!("--rounds: '{v}' is not a number"))?;
            }
            "--ops" => {
                let v = val_of("--ops")?;
                a.ops = v.parse().map_err(|_| format!("--ops: '{v}' is not a number"))?;
            }
            "--seed" => {
                let v = val_of("--seed")?;
                a.seed = parse_hex(&v)?;
            }
            "--st-only" => a.st_only = true,
            "--workloads" => {
                let v = val_of("--workloads")?;
                a.only = v.split(',').map(str::trim).map(String::from).collect();
            }
            "--out" => a.out = Some(val_of("--out")?),
            other => return Err(format!("unknown flag '{other}'\n{}", usage())),
        }
    }
    Ok(a)
}

fn parse_hex(v: &str) -> Result<u64, String> {
    let stripped = v.strip_prefix("0x").unwrap_or(v);
    u64::from_str_radix(stripped, 16).map_err(|_| format!("--seed: '{v}' is not hex"))
}

fn run_cli() -> Result<(), String> {
    let args = parse_args()?;
    match args.mode {
        Mode::List => {
            for w in alloc_bench::SUITE {
                let status = match w.status {
                    alloc_bench::Status::Ready => "ready",
                    alloc_bench::Status::Todo(note) => note,
                };
                println!("{:<14} threads={} mt_only={} {}", w.name, w.threads, w.mt_only, status);
            }
            Ok(())
        }
        Mode::Run => {
            let cfg = BenchConfig {
                rounds: args.rounds,
                ops: args.ops,
                seed: args.seed,
                st_only: args.st_only,
                only: args.only,
            };
            let res = run(&cfg);
            print!("{}", report::human_table(&res));
            if let Some(path) = args.out {
                let body = report::iai_lines(&res).join("\n") + "\n";
                std::fs::write(&path, body).map_err(|e| format!("--out {path}: {e}"))?;
                eprintln!("alloc-bench: iai lines written to {path}");
            }
            Ok(())
        }
    }
}
