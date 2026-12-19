//! Minimal global-allocator smoke: install alloc-st, print, allocate.
use alloc_st::GlobalStAlloc;

#[global_allocator]
static G: GlobalStAlloc = GlobalStAlloc;

fn main() {
    eprintln!("hello before alloc (stderr)");
    let v: Vec<u32> = (0..1024).collect();
    println!(
        "vec len {} sum {}",
        v.len(),
        v.iter().map(|&b| u64::from(b)).sum::<u64>()
    );
    println!("bye");
}
