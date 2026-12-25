use std::hint::black_box;

fn main() {
    let before = metrics::work();
    root(std::env::args().count());
    println!("work {}", metrics::work().wrapping_sub(before));
    println!("min {}", metrics::min_iteration());
}

#[measure(metrics::Cost)]
#[inline(never)]
fn root(n: usize) {
    #[measure(metrics::Cost, name = lp)]
    for i in 0..n {
        black_box(i);
    }
}
