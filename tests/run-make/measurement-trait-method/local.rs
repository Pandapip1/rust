use std::hint::black_box;

trait Work {
    #[measure(metrics::Size)]
    fn run(&self, input: &[u32]) -> u32;
}

struct Sum;
struct Squares;

impl Work for Sum {
    #[inline(never)]
    fn run(&self, input: &[u32]) -> u32 {
        input.iter().sum()
    }
}

impl Work for Squares {
    #[inline(never)]
    fn run(&self, input: &[u32]) -> u32 {
        input.iter().map(|value| value * value).sum()
    }
}

const SUM: usize = measured!(metrics::Size, <Sum as Work>::run);
const SQUARES: usize = measured!(metrics::Size, <Squares as Work>::run);

fn main() {
    assert!(SUM > 0, "the Sum impl is measured through the trait method");
    assert!(SQUARES > 0, "the Squares impl is measured through the trait method");
    assert_eq!(black_box(measured!(metrics::Size, <Sum as Work>::run)), SUM);
    assert_eq!(black_box(measured!(metrics::Size, <Squares as Work>::run)), SQUARES);
    assert_eq!(Sum.run(black_box(&[1, 2, 3])), 6);
    assert_eq!(Squares.run(black_box(&[1, 2, 3])), 14);
}
