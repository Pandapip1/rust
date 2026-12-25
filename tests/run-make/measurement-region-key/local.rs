use std::hint::black_box;

#[inline(never)]
#[measure(metrics::Size)]
fn fold(input: &[u32]) -> u32 {
    let mut sum = 0;
    #[measure(metrics::Size, name = scan)]
    for &value in input {
        sum += black_box(value);
    }
    sum
}

const FUNCTION: usize = measured!(metrics::Size, fold);
const SCAN: usize = measured!(metrics::Size, fold, scan);

fn main() {
    assert!(SCAN > 0, "the loop region has instructions");
    assert!(
        SCAN < FUNCTION,
        "the loop region measures less than the function: {SCAN} against {FUNCTION}"
    );
    assert_eq!(black_box(measured!(metrics::Size, fold)), FUNCTION);
    assert_eq!(black_box(measured!(metrics::Size, fold, scan)), SCAN);
    assert_eq!(fold(black_box(&[1, 2, 3])), 6);
}
