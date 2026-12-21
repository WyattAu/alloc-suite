#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
#[global_allocator]
static GA: alloc_st::GlobalStAlloc = alloc_st::GlobalStAlloc;

#[test]
fn read_chain_corrupt_diagnostics() {
    // The churn_st->vec_matrix bench sequence reproduced here: 16 B
    // churn (200k ops) then a mixed-size growth pattern.
    let mut churn: Vec<Vec<u8>> = Vec::new();
    for i in 0..200_000u32 {
        let mut v = Vec::with_capacity(16);
        v.extend_from_slice(&i.to_le_bytes());
        if churn.len() >= 4096 {
            churn.clear();
        }
        churn.push(v);
    }
    drop(churn);
    // mixed-size growth (vec_matrix shape)
    let mut vecs: Vec<Vec<u8>> = Vec::new();
    for n in 0..2000usize {
        let mut v = Vec::with_capacity(n * 16 + 1);
        v.extend(core::iter::repeat(n as u8).take(n * 16 + 1));
        vecs.push(v);
    }
    let sid = alloc_st::DIAG_SID.load(core::sync::atomic::Ordering::Relaxed);
    let head = alloc_st::DIAG_HEAD.load(core::sync::atomic::Ordering::Relaxed);
    let cs = alloc_st::DIAG_CS.load(core::sync::atomic::Ordering::Relaxed);
    let sp = alloc_st::DIAG_SP.load(core::sync::atomic::Ordering::Relaxed);
    let count = alloc_st::DIAG_COUNT.load(core::sync::atomic::Ordering::Relaxed);
    println!("DIAG count={count} sid={sid} head={head} cs={cs} sp={sp}");
    assert_eq!(count, 0, "chain corruption detected");
}
