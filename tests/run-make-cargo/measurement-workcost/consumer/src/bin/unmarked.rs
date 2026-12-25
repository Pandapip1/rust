use std::hint::black_box;

fn main() {
    root(std::env::args().count());
}

#[measure(metrics::Cost)]
#[inline(never)]
fn root(n: usize) {
    for i in 0..n {
        black_box(i);
    }
}
