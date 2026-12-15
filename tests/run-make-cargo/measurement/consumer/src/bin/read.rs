use std::hint::black_box;

type Bytes = metrics::Size;

#[inline(never)]
#[measure(Bytes)]
#[measure(metrics::Optimized)]
#[measure(metrics::BeforeSelection)]
fn fold<T: Copy + Into<u64>>(input: &[T]) -> u64 {
    let mut sum = 0;
    #[measure(metrics::Size, name = scan)]
    #[measure(metrics::Blocks, name = scan)]
    for &value in input {
        sum += black_box(value.into());
    }
    sum
}

const fn loop_size() -> usize {
    measured!(Bytes, fold::<u32>, scan)
}

#[inline(never)]
#[measure(metrics::Size)]
fn self_read(value: usize) -> usize {
    value + measured!(metrics::Size, self_read)
}

const LOOP_SIZE: usize = loop_size();
const FUNCTION_SIZE: usize = measured!(metrics::Size, fold::<u32>);
const BLOCKS: u64 = measured!(metrics::Blocks, fold::<u32>, scan);

type Costs = (u64, u64, u64, i128);
const OPTIMIZED: Costs = measured!(metrics::Optimized, fold::<u32>);
const BEFORE_SELECTION: Costs = measured!(metrics::BeforeSelection, fold::<u32>);

fn main() {
    for (instructions, available, unavailable, _) in [OPTIMIZED, BEFORE_SELECTION] {
        assert!(instructions > 0);
        assert!(available > 0);
        assert_eq!(available + unavailable, 4 * instructions);
    }
    assert_eq!(OPTIMIZED, measured!(metrics::Optimized, fold::<u32>));
    assert_eq!(BEFORE_SELECTION, measured!(metrics::BeforeSelection, fold::<u32>));
    assert_eq!(fold(black_box(&[1_u32, 2, 3])), 6);
    assert_eq!(fold(black_box(&[3_u8, 4])), 7);
    let runtime = black_box(loop_size as fn() -> usize);
    assert_eq!(runtime(), LOOP_SIZE);
    assert!(LOOP_SIZE > 0);
    assert!(FUNCTION_SIZE >= LOOP_SIZE);
    assert!(BLOCKS > 0);
    assert!(measured!(Bytes, fold::<u8>, scan) > 0);
    assert!(self_read(black_box(10)) > 10);
}
