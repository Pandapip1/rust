fn main() {
    let before = metrics::work();
    root(std::env::args().count());
    println!("work {}", metrics::work().wrapping_sub(before) > 0);
    println!("ir_hash {:032x}", metrics::ir_hash());
    println!("triple {}", metrics::triple());
}

#[measure(metrics::Cost)]
#[inline(never)]
fn root(n: usize) {
    for i in 0..n {
        std::hint::black_box(i);
    }
    #[cfg(variant)]
    for i in 0..n {
        std::hint::black_box(i + 1);
    }
}
