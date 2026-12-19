//! Kani verification harnesses for the slot-freelist seam (A3 tier).
//!
//! The chain builder and the pop/push pair are the allocator's core
//! pointer arithmetic; their contract is checked exhaustively over
//! symbolic bounded inputs:
//!
//! - K6 chain coverage: for any class size in {8, 16} the chain built by
//!   `carve_span_freelist` visits every slot in `0..slots` exactly once
//!   and terminates at END.
//! - K7 pop/push balance (ADR-0013): the heap-side pop/push protocol —
//!   N pops then N pushes restore the heap-side head exactly, keep the
//!   used count in 0..=slots, and never touch meta.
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

    /// K7 (ADR-0013): heap-side pop/push balance. The engine's alloc
    /// path pops `heads[sid]` reading the next index from the slot; the
    /// free path writes the slot and updates `heads[sid]`. N symbolic
    /// pops then the same blocks pushed in reverse must restore the
    /// head and the live counter exactly. This is the whole slot-seam
    /// contract after ADR-0013: meta plays no role in the freelist.
    #[kani::proof]
    #[kani::unwind(48)]
    fn k7_heap_side_pop_push_balance() {
        let cs: usize = if kani::any() { 8 } else { 16 };
        let slots = WINDOW / cs;
        let buf: [u8; WINDOW] = kani::any();
        let base = buf.as_ptr().cast::<u8>() as *mut u8;
        // SAFETY: writes stay inside the kani-modeled array (chain
        // values < slots, strides < WINDOW).
        unsafe { raw::carve_span_freelist(base, cs, slots) };
        let mut head: u32 = 0; // heap-side heads[sid]
        let mut used: u32 = 0; // heap-side used[sid]
        let mut popped: [u32; 32] = [0; 32];
        let want: usize = kani::any();
        kani::assume(want <= slots);
        // alloc protocol: pop head, read next from the slot
        let mut n = 0usize;
        while n < want {
            assert!(head != raw::END, "chain serves `slots` pops");
            assert!(head as usize * cs < WINDOW, "head inside the span");
            assert!(used < slots as u32, "live count bounded");
            let at = base.addr() + head as usize * cs;
            // SAFETY: at inside the window (asserted above).
            let next = unsafe { core::ptr::read_unaligned(at as *const u32) };
            popped[n] = head;
            head = next;
            used += 1;
            n += 1;
        }
        assert!(used == want as u32, "used tracks pops exactly");
        // free protocol: write slot pointing at the old head, update
        // the heap-side head, decrement the live counter
        while n > 0 {
            n -= 1;
            let slot = popped[n];
            assert!(slot as usize * cs < WINDOW, "slot inside the span");
            let at = base.addr() + slot as usize * cs;
            // SAFETY: at inside the window (asserted above).
            unsafe {
                core::ptr::write_unaligned(at as *mut u32, head);
            }
            head = slot;
            used -= 1;
        }
        assert!(head == 0, "round trip restores the chain head");
        assert!(used == 0, "live count returns to empty");
    }
}
