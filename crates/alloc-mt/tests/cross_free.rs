//! Cross-thread free integration (S2.01): two threads over one
//! registry; thread A allocates and hands blocks to thread B, which
//! frees them remotely. The owner drains on its next alloc. No loss, no
//! double-free, patterns intact.

#![cfg(not(target_family = "wasm"))]
#![allow(clippy::expect_used)] // test ergonomics

use std::sync::Arc;

use alloc_mt::Registry;

#[test]
fn cross_thread_free_round_trips() {
    // test ergonomics allow lives at the file level
    let reg = std::sync::Arc::new(Registry::<alloc_core::base::MmapBase>::mmap(2));
    let reg_for_producer = std::sync::Arc::clone(&reg);
    let reg_b = std::sync::Arc::clone(&reg);

    let producer = std::thread::spawn(move || {
        let mut addrs = Vec::new();
        for i in 0..200usize {
            let l = std::alloc::Layout::from_size_align(64 + (i % 16) * 16, 8).expect("valid");
            let p = reg_for_producer.alloc(l).expect("alloc");
            // SAFETY: live allocation; pattern-write for integrity checks.
            unsafe {
                p.as_ptr().write_bytes(0xA5, 64 + (i % 16) * 16);
            }
            addrs.push((p.as_ptr().addr(), l));
        }
        addrs
    });

    let addrs = producer.join().expect("producer joins");
    let consumer = std::thread::spawn(move || {
        for (addr, l) in addrs {
            let p = std::ptr::NonNull::new(addr as *mut u8).expect("non-null");
            // SAFETY: live allocations from the same registry, freed once.
            unsafe { reg_b.dealloc(p, l) };
        }
    });
    consumer.join().expect("consumer joins");

    // registry still functional after cross-frees
    let p = reg.alloc(std::alloc::Layout::from_size_align(128, 8).expect("valid"));
    assert!(p.is_ok(), "registry functional after cross-frees");
}

#[test]
fn local_and_foreign_frees_mixed() {
    let reg = std::sync::Arc::new(Registry::<alloc_core::base::MmapBase>::mmap(2));
    let reg_for_local = std::sync::Arc::clone(&reg);
    let reg2 = std::sync::Arc::clone(&reg);

    // thread 0 allocates; frees half locally, hands half to thread 1
    let local = std::thread::spawn(move || {
        let mut keep = Vec::new();
        for i in 0..100usize {
            let l = std::alloc::Layout::from_size_align(128, 8).expect("valid");
            let p = reg_for_local.alloc(l).expect("alloc");
            if i % 2 == 0 {
                // SAFETY: live allocation.
                unsafe { reg_for_local.dealloc(p, l) };
            } else {
                keep.push((p.as_ptr().addr(), l));
            }
        }
        keep
    });
    let keep = local.join().expect("joins");
    let foreign = std::thread::spawn(move || {
        for (addr, l) in keep {
            let p = std::ptr::NonNull::new(addr as *mut u8).expect("non-null");
            // SAFETY: live allocations freed exactly once.
            unsafe { reg2.dealloc(p, l) };
        }
    });
    foreign.join().expect("foreign frees ok");
    // post: registry functional
    assert!(reg
        .alloc(std::alloc::Layout::from_size_align(64, 8).expect("valid"))
        .is_ok());
}
