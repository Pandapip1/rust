use std::hint::black_box;

extern "C" {
    fn getpid() -> i32;
}

fn main() {
    root(std::env::args().count());
    println!("min {}", metrics::min_iteration());
}

#[measure(metrics::Cost)]
#[inline(never)]
fn root(n: usize) {
    #[measure(metrics::Cost, name = lp)]
    for i in 0..n {
        black_box(i);
        black_box(unsafe { getpid() });
    }
}
