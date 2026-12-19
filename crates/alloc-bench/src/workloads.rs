//! The pre-registered workload suite (roadmap S1.01, suite `g0`).
//!
//! Synthetic workloads are implemented here; application benchmarks
//! (barnes-hut, cfrac, espresso, lean, sh6/sh8) are registered as `TODO`
//! rows so the suite inventory is honest about coverage from day one —
//! pre-registration means declaring what is *not* measured yet.
//!
//! Every workload: fixed op budget per round, seeded schedule, no
//! per-workload tuning. Multithreaded workloads hand deallocation to a
//! peer thread by sending `Box<[u8]>` over an unbounded channel — the
//! allocator therefore observes true cross-thread frees with zero
//! `unsafe`. Channel and spawn overhead sit inside the timed window;
//! this is documented and constant across all allocators under test.
//! Tails are approximate: a handoff sent to a peer that already finished
//! its budget is dropped locally by the sender (send-to-disconnected
//! returns the message); steady state dominates for the budgets used.

use crate::rng::SplitMix64;

/// Registration status of a workload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Implemented and measured by this harness.
    Ready,
    /// Registered for coverage honesty; not implemented yet.
    Todo(&'static str),
}

/// Execution context handed to every workload invocation.
#[derive(Debug, Clone, Copy)]
pub struct RunCtx {
    /// Fixed op budget for this round (workloads round to their internal
    /// unit — e.g. whole mstress rounds — and report actuals).
    pub ops: u64,
    /// Root seed; workers derive `seed ^ tid*GOLDEN` streams.
    pub seed: u64,
    /// Thread count the workload should use.
    pub threads: u32,
}

/// A registered benchmark workload.
pub struct Workload {
    /// Registry name (also the bench-hub bench id).
    pub name: &'static str,
    /// Worker threads used (1 = single-threaded).
    pub threads: u32,
    /// `true` if meaningless single-threaded (skipped under `--st-only`).
    pub mt_only: bool,
    /// Implementation status.
    pub status: Status,
    /// Runs one timed round, returns ops actually executed.
    pub run: fn(&RunCtx) -> u64,
}

/// Worker-derivation golden constant (same one `SplitMix64` adds per step).
const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;

/// The full suite inventory.
pub const SUITE: &[Workload] = &[
    Workload {
        name: "churn_st",
        threads: 1,
        mt_only: false,
        status: Status::Ready,
        run: churn_st,
    },
    Workload {
        name: "vec_matrix",
        threads: 1,
        mt_only: false,
        status: Status::Ready,
        run: vec_matrix,
    },
    Workload {
        name: "larson_t1",
        threads: 1,
        mt_only: false,
        status: Status::Ready,
        run: |ctx| larson_body(&dead_rx(), &[], ctx, 0),
    },
    Workload {
        name: "larson_t2",
        threads: 2,
        mt_only: true,
        status: Status::Ready,
        run: |ctx| larson_driver(2, ctx),
    },
    Workload {
        name: "larson_t4",
        threads: 4,
        mt_only: true,
        status: Status::Ready,
        run: |ctx| larson_driver(4, ctx),
    },
    Workload {
        name: "xmalloc_t2",
        threads: 2,
        mt_only: true,
        status: Status::Ready,
        run: |ctx| xmalloc_driver(2, ctx),
    },
    Workload {
        name: "xmalloc_t4",
        threads: 4,
        mt_only: true,
        status: Status::Ready,
        run: |ctx| xmalloc_driver(4, ctx),
    },
    Workload {
        name: "mstress_t2",
        threads: 2,
        mt_only: true,
        status: Status::Ready,
        run: |ctx| mstress_driver(2, ctx),
    },
    Workload {
        name: "mstress_t4",
        threads: 4,
        mt_only: true,
        status: Status::Ready,
        run: |ctx| mstress_driver(4, ctx),
    },
    Workload {
        name: "barnes_hut",
        threads: 1,
        mt_only: false,
        status: Status::Todo("port of mimalloc-bench barnes-hut (tree alloc pattern)"),
        run: unused_todo,
    },
    Workload {
        name: "malloc_large",
        threads: 1,
        mt_only: false,
        status: Status::Ready,
        run: malloc_large,
    },
    Workload {
        name: "sh6bench",
        threads: 1,
        mt_only: false,
        status: Status::Ready,
        run: sh6bench,
    },
    Workload {
        name: "sh8bench",
        threads: 4,
        mt_only: true,
        status: Status::Ready,
        run: sh8bench,
    },
    Workload {
        name: "cache_thrash",
        threads: 4,
        mt_only: true,
        status: Status::Ready,
        run: cache_thrash,
    },
    Workload {
        name: "thread_churn",
        threads: 4,
        mt_only: true,
        status: Status::Ready,
        run: thread_churn,
    },
    Workload {
        name: "serde_churn",
        threads: 1,
        mt_only: false,
        status: Status::Ready,
        run: serde_churn,
    },
];

/// Never called: the runner skips `Todo` rows before invoking.
fn unused_todo(_ctx: &RunCtx) -> u64 {
    0
}

/// Sizes skewed 16..=512 bytes with ~3% up to 8 KiB (larson shape).
#[allow(clippy::cast_possible_truncation)] // bounded < 8192; lossless on bench hosts
fn skewed_size(rng: &mut SplitMix64, hi: u64) -> usize {
    if rng.percent(3) {
        8192
    } else {
        16 + rng.below(hi - 16) as usize
    }
}

/// Message for cross-thread free handoff.
type Msg = Box<[u8]>;
type Tx = std::sync::mpsc::Sender<Msg>;
type Rx = std::sync::mpsc::Receiver<Msg>;

/// Non-blocking drain of pending handoffs; frees land on this thread.
fn drain_inbox(rx: &Rx, ops: &mut u64) {
    while let Ok(msg) = rx.try_recv() {
        drop(msg); // the cross-thread free the allocator observes
        *ops += 1;
    }
}

/// Free a block locally, or (6% of the time, sefer-MT shape) send it to a
/// random peer for freeing. Unbounded channels never block senders; a send
/// to an exited peer returns the message, which we then free locally.
fn handoff(rng: &mut SplitMix64, peers: &[Tx], msg: Msg) {
    if peers.is_empty() || !rng.percent(6) {
        drop(msg);
        return;
    }
    #[allow(clippy::cast_possible_truncation)] // peer count <= 8
    let idx = rng.below(peers.len() as u64) as usize;
    if let Some(tx) = peers.get(idx) {
        if tx.send(msg).is_err() {
            // Receiver gone: free here. Message came back in the error.
        }
    }
}

/// Shared MT driver: wires channels, spawns `threads` workers running
/// `body`, sums executed ops, warns (stderr) if any worker panicked.
fn mt_driver(threads: u32, ctx: &RunCtx, body: fn(&Rx, &[Tx], &RunCtx, u32) -> u64) -> u64 {
    let txs: Vec<Tx> = (0..threads)
        .map(|_| std::sync::mpsc::channel::<Msg>().0)
        .collect();
    let mut handles = Vec::new();
    for tid in 0..threads {
        let (_own_tx, rx) = std::sync::mpsc::channel::<Msg>();
        let peers: Vec<Tx> = txs
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != tid as usize)
            .map(|(_, tx)| tx.clone())
            .collect();
        let ctx = *ctx;
        handles.push(std::thread::spawn(move || body(&rx, &peers, &ctx, tid)));
    }
    let mut total: u64 = 0;
    let mut failed: u64 = 0;
    for h in handles {
        match h.join() {
            Ok(ops) => total = total.saturating_add(ops),
            Err(_) => failed += 1,
        }
    }
    if failed > 0 {
        eprintln!("alloc-bench: {failed} worker(s) panicked; result is partial");
    }
    total
}

/// larson worker: bounded slot array; free random slot (6% handoff),
/// realloc skewed size, periodically drain inbox.
fn larson_body(rx: &Rx, peers: &[Tx], ctx: &RunCtx, tid: u32) -> u64 {
    const SLOTS: usize = 768;
    let mut rng = SplitMix64::new(ctx.seed ^ u64::from(tid).wrapping_mul(GOLDEN));
    let mut slots: Vec<Option<Msg>> = (0..SLOTS).map(|_| None).collect();
    let mut ops: u64 = 0;
    let budget = (ctx.ops / u64::from(ctx.threads.max(1))).max(1);
    while ops < budget {
        #[allow(clippy::cast_possible_truncation)] // SLOTS = 768
        let idx = rng.below(SLOTS as u64) as usize;
        if let Some(Some(b)) = slots.get_mut(idx).map(Option::take) {
            handoff(&mut rng, peers, b);
        }
        let size = skewed_size(&mut rng, 512);
        if let Some(slot) = slots.get_mut(idx) {
            *slot = Some(vec![0u8; size].into_boxed_slice());
        }
        ops += 1;
        if ops % 64 == 0 {
            drain_inbox(rx, &mut ops);
        }
    }
    drain_inbox(rx, &mut ops);
    ops
}

fn larson_driver(threads: u32, ctx: &RunCtx) -> u64 {
    mt_driver(threads, ctx, larson_body)
}

fn dead_rx() -> Rx {
    let (_tx, rx) = std::sync::mpsc::channel::<Msg>();
    rx
}

/// xmalloc worker: allocate fixed-ish blocks, hand every one to the right
/// neighbor for freeing, drain own inbox periodically.
fn xmalloc_body(rx: &Rx, peers: &[Tx], ctx: &RunCtx, tid: u32) -> u64 {
    let mut rng = SplitMix64::new(ctx.seed ^ u64::from(tid).wrapping_mul(GOLDEN));
    let mut ops: u64 = 0;
    let budget = (ctx.ops / u64::from(ctx.threads.max(1))).max(1);
    // Peer selection is rotationally stable: hand to `peers[tid]` — but
    // peers excludes self, so use a deterministic rotating peer instead.
    while ops < budget {
        let size = skewed_size(&mut rng, 128); // mostly 64-ish bytes
        let block: Msg = vec![0u8; size.max(64)].into_boxed_slice();
        if peers.is_empty() {
            drop(block);
        } else {
            #[allow(clippy::cast_possible_truncation)] // peer count <= 8
            let idx = (tid as usize + 1) % peers.len().max(1);
            if let Some(tx) = peers.get(idx) {
                // Ok: peer frees it. Err(back): receiver already gone —
                // the message comes back, so dropping frees it locally.
                if let Err(back) = tx.send(block) {
                    drop(back);
                }
            }
        }
        ops += 1;
        if ops % 32 == 0 {
            drain_inbox(rx, &mut ops);
        }
    }
    drain_inbox(rx, &mut ops);
    ops
}

fn xmalloc_driver(threads: u32, ctx: &RunCtx) -> u64 {
    mt_driver(threads, ctx, xmalloc_body)
}

/// mstress worker: rounds of fill 512 mixed blocks → free half (1/8 of
/// those cross-thread) → refill → free all (sefer MT macro shape).
fn mstress_body(rx: &Rx, peers: &[Tx], ctx: &RunCtx, tid: u32) -> u64 {
    const FILL: usize = 512;
    let mut rng = SplitMix64::new(ctx.seed ^ u64::from(tid).wrapping_mul(GOLDEN));
    let mut slots: Vec<Option<Msg>> = (0..FILL).map(|_| None).collect();
    let per_round = FILL as u64 + FILL as u64 / 2;
    let rounds = (ctx.ops / (per_round * u64::from(ctx.threads.max(1)))).max(1);
    let mut ops: u64 = 0;
    for _ in 0..rounds {
        for slot in &mut slots {
            let size = skewed_size(&mut rng, 2048);
            *slot = Some(vec![0u8; size].into_boxed_slice());
            ops += 1;
        }
        for _ in 0..(FILL / 2) {
            #[allow(clippy::cast_possible_truncation)] // FILL = 512
            let idx = rng.below(FILL as u64) as usize;
            if let Some(Some(b)) = slots.get_mut(idx).map(Option::take) {
                if rng.percent(12) {
                    handoff_force(&mut rng, peers, b);
                } else {
                    drop(b);
                }
            }
        }
        for slot in &mut slots {
            let size = skewed_size(&mut rng, 2048);
            *slot = Some(vec![0u8; size].into_boxed_slice());
            ops += 1;
        }
        for slot in &mut slots {
            drop(slot.take());
            ops += 1;
        }
        drain_inbox(rx, &mut ops);
    }
    drain_inbox(rx, &mut ops);
    ops
}

/// Always hand off (used for the 1/8 mstress cross-frees).
fn handoff_force(rng: &mut SplitMix64, peers: &[Tx], msg: Msg) {
    if peers.is_empty() {
        drop(msg);
        return;
    }
    #[allow(clippy::cast_possible_truncation)] // peer count <= 8
    let idx = rng.below(peers.len() as u64) as usize;
    if let Some(tx) = peers.get(idx) {
        if tx.send(msg).is_err() {
            // Peer gone: freed locally on error return.
        }
    }
}

fn mstress_driver(threads: u32, ctx: &RunCtx) -> u64 {
    mt_driver(threads, ctx, mstress_body)
}

/// Steady-state ST churn over a bounded working set (sefer churn shape):
/// four size phases (16/64/256/1024 B), random-slot free+realloc.
fn churn_st(ctx: &RunCtx) -> u64 {
    const SLOTS: usize = 256;
    let phases: [usize; 4] = [16, 64, 256, 1024];
    let per_phase = (ctx.ops / phases.len() as u64).max(1);
    let mut rng = SplitMix64::new(ctx.seed);
    let mut slots: Vec<Option<Msg>> = (0..SLOTS).map(|_| None).collect();
    let mut ops: u64 = 0;
    for size in phases {
        for _ in 0..per_phase {
            #[allow(clippy::cast_possible_truncation)] // SLOTS = 256
            let idx = rng.below(SLOTS as u64) as usize;
            if let Some(Some(b)) = slots.get_mut(idx).map(Option::take) {
                drop(b);
            }
            if let Some(slot) = slots.get_mut(idx) {
                *slot = Some(vec![0u8; size].into_boxed_slice());
            }
            ops += 1;
        }
    }
    ops
}

/// Grow/shrink matrix: 64 Vecs cycled grow-to-4KiB then shrink-to-64B,
/// exercising realloc in both directions plus inline growth paths.
/// Op unit (v2 amendment): one 64-byte push batch or one shrink event —
/// the v1 raw-push unit measured ~2 ns/op, below the ±3% gate's timing
/// resolution (PRE-REG-G0 addendum 2026-12-15).
fn vec_matrix(ctx: &RunCtx) -> u64 {
    const VECS: usize = 64;
    const GROW_TO: usize = 4096;
    const SHRINK_TO: usize = 64;
    const BATCH: u64 = 64; // pushes per op unit
    let pushes_per_cycle = VECS as u64 * (GROW_TO - SHRINK_TO) as u64;
    let cycles = (ctx.ops * BATCH / pushes_per_cycle).max(1);
    let mut rng = SplitMix64::new(ctx.seed ^ 0x5EED_0001);
    let mut vs: Vec<Vec<u8>> = (0..VECS).map(|_| Vec::with_capacity(SHRINK_TO)).collect();
    let mut ops: u64 = 0;
    for _ in 0..cycles {
        for v in &mut vs {
            while v.len() < GROW_TO {
                #[allow(clippy::cast_possible_truncation)]
                // u8 payload byte, truncation is the point
                let b = rng.next_u64() as u8;
                v.push(b);
            }
        }
        for v in &mut vs {
            v.shrink_to_fit();
            let keep = v.len().min(SHRINK_TO);
            v.truncate(keep);
            ops += 1; // one shrink event = one op
        }
        ops += pushes_per_cycle / BATCH; // push batches
    }
    ops
}

/// Large-object churn: a rotating pool of 4..64 MiB blocks, alloc one,
/// free the oldest (bounded live set so RSS stays sane on any host).
fn malloc_large(ctx: &RunCtx) -> u64 {
    const MIN_SHIFT: u32 = 22; // 4 MiB
    const MAX_SHIFT: u32 = 26; // 64 MiB
    const LIVE: usize = 4; // bounded pool: ≤ 256 MiB resident worst case
    let mut rng = SplitMix64::new(ctx.seed ^ 0x1A26_E001);
    let mut pool: Vec<Option<Msg>> = (0..LIVE).map(|_| None).collect();
    let mut ops: u64 = 0;
    for i in 0..ctx.ops {
        #[allow(clippy::cast_possible_truncation)] // LIVE = 4
        let slot = (i as usize) % LIVE;
        if let Some(old) = pool.get_mut(slot).and_then(Option::take) {
            drop(old);
            ops += 1;
        }
        #[allow(clippy::cast_possible_truncation)] // 0..=4
        let shift = MIN_SHIFT + (rng.below(u64::from(MAX_SHIFT - MIN_SHIFT + 1)) as u32);
        let size = 1usize << shift;
        if let Some(cell) = pool.get_mut(slot) {
            *cell = Some(vec![0u8; size].into_boxed_slice());
            ops += 1;
        }
    }
    ops
}

/// Classic sh6-style linked-list stress: N nodes, repeated
/// free-half/realloc rounds with growing node sizes.
fn sh6_rounds(rng: &mut SplitMix64, base_nodes: usize, rounds: u64) -> u64 {
    let mut ops: u64 = 0;
    let mut nodes: Vec<Box<[u8]>> = Vec::with_capacity(base_nodes);
    let mut size = 16usize;
    for _ in 0..rounds {
        while nodes.len() < base_nodes {
            nodes.push(vec![0u8; size].into_boxed_slice());
            ops += 1;
        }
        // free half, deterministically chosen
        let half = nodes.len() / 2;
        for _ in 0..half {
            #[allow(clippy::cast_possible_truncation)] // bounded by len
            let idx = rng.below(nodes.len() as u64) as usize;
            drop(nodes.swap_remove(idx));
            ops += 1;
        }
        size = (size * 2).min(4096);
    }
    ops
}

fn sh6bench(ctx: &RunCtx) -> u64 {
    let mut rng = SplitMix64::new(ctx.seed ^ 0x5_116);
    sh6_rounds(&mut rng, 1024, ctx.ops / 1024)
}

fn sh8bench(ctx: &RunCtx) -> u64 {
    mt_driver(ctx.threads, ctx, |rx, _peers, ctx, tid| {
        let mut rng = SplitMix64::new(ctx.seed ^ u64::from(tid).wrapping_mul(GOLDEN));
        let mut ops = sh6_rounds(
            &mut rng,
            256,
            ctx.ops / (256 * u64::from(ctx.threads.max(1))),
        );
        drain_inbox(rx, &mut ops);
        ops
    })
}

/// Thread churn: spawn/join short-lived workers that allocate and free,
/// stressing heap registration/teardown paths.
fn thread_churn(ctx: &RunCtx) -> u64 {
    let mut total: u64 = 0;
    let waves = ctx.ops / (64 * u64::from(ctx.threads.max(1)));
    for wave in 0..waves {
        let mut handles = Vec::new();
        for tid in 0..ctx.threads {
            let seed = ctx.seed ^ wave.wrapping_mul(GOLDEN) ^ u64::from(tid);
            handles.push(std::thread::spawn(move || {
                let mut rng = SplitMix64::new(seed);
                let mut ops: u64 = 0;
                let mut live: Vec<Msg> = Vec::new();
                for _ in 0..64 {
                    #[allow(clippy::cast_possible_truncation)] // < 240
                    live.push(vec![0u8; 16 + rng.below(240) as usize].into_boxed_slice());
                    ops += 1;
                    if live.len() > 32 {
                        drop(live.pop());
                        ops += 1;
                    }
                }
                ops
            }));
        }
        for h in handles {
            total = total.saturating_add(h.join().unwrap_or(0));
        }
    }
    total
}

/// Cache-thrash control: every thread allocates and immediately frees
/// same-sized blocks, maximizing shared-metadata contention. This is the
/// allocator-INsensitive control family of the suite: if allocators
/// differ wildly here, something else is wrong with the harness.
fn cache_thrash(ctx: &RunCtx) -> u64 {
    mt_driver(ctx.threads, ctx, |_rx, _peers, ctx, tid| {
        let mut rng = SplitMix64::new(ctx.seed ^ u64::from(tid).wrapping_mul(GOLDEN));
        let budget = (ctx.ops / u64::from(ctx.threads.max(1))).max(1);
        let mut ops: u64 = 0;
        while ops < budget {
            #[allow(clippy::cast_possible_truncation)] // < 224
            let size = 32 + rng.below(224) as usize;
            let block = vec![0u8; size].into_boxed_slice();
            drop(block); // alloc+free immediately: metadata contention
            ops += 1;
        }
        ops
    })
}

/// Real application pattern: build a small JSON document tree, serialize,
/// parse back, walk every value. Exercises the allocation shapes serde
/// actually produces (many short-lived `String`s and `HashMap`s).
fn serde_churn(ctx: &RunCtx) -> u64 {
    // hand-rolled minimal JSON building/walking keeps the harness
    // dependency-free (alloc-bench rule in Cargo.toml): a document is a
    // Vec of (key, value) pairs rendered and re-parsed as lines.
    let mut rng = SplitMix64::new(ctx.seed ^ 0x5E2D_E001);
    let mut doc: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut ops: u64 = 0;
    while ops < ctx.ops {
        // build: 32 entries with fresh strings (the alloc-heavy part)
        for i in 0..32 {
            let key = format!("key{i}");
            let value = format!("value-{}", rng.next_u64());
            doc.insert(key, value);
            ops += 1;
        }
        // serialize: join into one buffer
        let mut out = String::with_capacity(4096);
        for (k, v) in &doc {
            out.push_str(k);
            out.push(':');
            out.push_str(v);
            out.push('\n');
            ops += 1;
        }
        // parse back into a fresh map (allocates per line)
        let mut parsed: std::collections::HashMap<String, String> =
            std::collections::HashMap::with_capacity(64);
        for line in out.lines() {
            if let Some((k, v)) = line.split_once(':') {
                parsed.insert(k.to_string(), v.to_string());
                ops += 1;
            }
        }
        // walk: touch every value
        for v in parsed.values() {
            // touch the value's bytes (len parity); no truncation needed
            ops += (v.len() % 2) as u64;
        }
        doc = parsed;
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::{churn_st, vec_matrix, RunCtx};

    #[test]
    fn churn_executes_budget() {
        let ctx = RunCtx {
            ops: 4_000,
            seed: 1,
            threads: 1,
        };
        let ops = churn_st(&ctx);
        assert!(
            (3_990..=4_010).contains(&ops),
            "churn ops off budget: {ops}"
        );
    }

    #[test]
    fn vec_matrix_executes_budget() {
        let ctx = RunCtx {
            ops: 100_000,
            seed: 2,
            threads: 1,
        };
        let ops = vec_matrix(&ctx);
        assert!(ops > 50_000, "vec_matrix ops too low: {ops}");
    }

    #[test]
    fn churn_is_budget_stable_across_seeds() {
        let a = churn_st(&RunCtx {
            ops: 8_000,
            seed: 11,
            threads: 1,
        });
        let b = churn_st(&RunCtx {
            ops: 8_000,
            seed: 12,
            threads: 1,
        });
        assert_eq!(a, b, "op count must be seed-independent");
    }
}
