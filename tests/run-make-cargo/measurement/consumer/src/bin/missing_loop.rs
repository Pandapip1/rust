#[measure(metrics::Size)]
#[inline(never)]
fn marked() {
    #[measure(metrics::Size, name = scan)]
    while std::hint::black_box(false) {}
}

const SIZE: usize = measured!(metrics::Size, marked, absent);

fn main() {
    std::hint::black_box(SIZE);
}
