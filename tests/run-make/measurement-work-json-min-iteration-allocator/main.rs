use std::hint::black_box;

fn main() {
    root(std::env::args().count());
    println!("min {}", metrics::min_iteration());
}

#[measure(metrics::Cost)]
#[inline(never)]
fn root(n: usize) {
    #[measure(metrics::Cost, name = lp)]
    for i in 0..n {
        black_box(Box::new(i));
    }
}
