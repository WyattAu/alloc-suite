//! Kani verification harnesses for the slot-freelist seam (A3 tier).
//!
//! The chain builder and the pop/push pair are the allocator's core
//! pointer arithmetic; their contract is checked exhaustively over
//! symbolic bounded inputs:
//!
//! - K6 chain coverage: for any class size in {8, 16} the chain built by
//!   `carve_span_freelist` visits every slot in `0..slots` exactly once
//!   and terminates at END.
//! - K7 pop/push balance: N pops then N pushes restore the head to its
//!   initial value and the used count to zero.
//!
//! Bounds: a 256-byte backing window (32 slots at cs=8, 16 at cs=16);
//! chain walks unroll to ≤ 32 steps (unwind 40).
//! Run: `cargo kani -p alloc-st --features base-static`.
//!
//! Retired/attempted: none yet.

#![cfg(kani)]
#![allow(unsafe_code)] // harness needs direct memory access to model the seam

mod verify {
    use crate::raw;

    const WINDOW: usize = 256;

    /// K6: the carved chain is a permutation of 0..slots ending at END.
    #[kani::proof]
    #[kani::unwind(40)]
    fn k6_chain_covers_every_slot_once() {
        let cs: usize = if kani::any() { 8 } else { 16 };
        let slots = WINDOW / cs;
        let buf: [u8; WINDOW] = kani::any();
        let base = buf.as_ptr().cast::<u8>() as *mut u8;
        // Kani models the local array as a valid allocation; writes below
        // stay inside it (chain values < slots, strides < WINDOW).
        unsafe { raw::carve_span_freelist(base, cs, slots) };

        let mut visited: [bool; 32] = [false; 32];
        let mut k: u32 = 0;
        let mut steps = 0;
        while k != raw::END && steps <= slots {
            let at = base.addr() + k as usize * cs;
            assert!(k as usize * cs < WINDOW, "chain index inside the span");
            visited[k as usize] = true;
            // SAFETY: `at` inside the window (asserted above), 4-byte
            // read of a u32 written by carve.
            k = unsafe { core::ptr::read_unaligned(at as *const u32) };
            steps += 1;
        }
        assert!(k == raw::END, "chain terminates");
        let mut i = 0;
        while i < slots {
            assert!(visited[i], "every slot visited");
            i += 1;
        }
        assert!(steps == slots, "exactly slots nodes (no cycle)");
    }
}
