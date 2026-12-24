#[inline(never)]
#[measure(metrics::Size)]
fn increment(value: usize) -> usize {
    value.wrapping_add(1)
}

const SIZE: usize = measured!(metrics::Size, increment);

fn main() {
    assert!(SIZE > 0);
    assert_eq!(std::hint::black_box(measured!(metrics::Size, increment)), SIZE);
    assert_eq!(increment(std::hint::black_box(2)), 3);
}
