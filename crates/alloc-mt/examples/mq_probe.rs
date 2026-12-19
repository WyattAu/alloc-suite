//! Single-threaded smoke probe for `MessageQueue`: pushes past capacity,
//! pops everything back. Found the ADR-0014 livelock in seconds.
use alloc_mt::remote::{Cell, MessageQueue};

fn main() {
    let ring: &'static [Cell] = Box::leak(
        (0..1024)
            .map(Cell::new)
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let q = MessageQueue::new(ring);
    let mut pushed = 0;
    for i in 0..2000usize {
        if q.try_push(i) {
            pushed += 1;
        }
    }
    println!("pushed {pushed}/2000");
    let mut popped = 0;
    while let Some(v) = q.try_pop() {
        let _ = v;
        popped += 1;
    }
    println!("popped {popped}");
}
