//! LIFO reuse trace: alloc -> free -> alloc, print addresses.
#![allow(clippy::unwrap_used)] // example: fixed sizes
use alloc_st::GlobalStAlloc;

#[global_allocator]
static G: GlobalStAlloc = GlobalStAlloc;

fn main() {
    let l = std::alloc::Layout::from_size_align(128, 8).unwrap();
    let a = unsafe { std::alloc::alloc(l) };
    std::eprintln!("a = {a:?}");
    unsafe { std::alloc::dealloc(a, l) };
    let b = unsafe { std::alloc::alloc(l) };
    std::eprintln!("b = {b:?}");
    unsafe { std::alloc::dealloc(b, l) };
}
