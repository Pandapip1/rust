use std::hint::black_box;

fn main() {
    let n = std::env::args().count();
    root_a(n);
    root_b(n);
}

#[measure(metrics::Cost)]
#[inline(never)]
fn root_a(n: usize) {
    #[measure(metrics::Cost, name = lp)]
    for i in 0..n {
        black_box(i);
    }
    leaf(n);
}

#[measure(metrics::Cost)]
#[inline(never)]
fn root_b(n: usize) {
    leaf(n);
}

#[inline(never)]
fn leaf(n: usize) {
    black_box(n);
}
