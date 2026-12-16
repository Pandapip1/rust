use std::hint::black_box;

type Bytes = metrics::Size;

#[inline(never)]
#[measure(Bytes)]
#[measure(metrics::ByteCount)]
#[measure(metrics::Scaled<T, 2>)]
#[measure(metrics::Scaled<T, 3>)]
#[measure(metrics::Optimized)]
#[measure(metrics::BeforeSelection)]
fn fold<T: Copy + Into<u64>>(input: &[T]) -> u64 {
    let mut sum = 0;
    #[measure(metrics::Size, name = scan)]
    #[measure(metrics::Blocks, name = scan)]
    #[measure(metrics::Scaled<u8, 2>, name = scan)]
    #[measure(metrics::Scaled<u16, 2>, name = scan)]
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

#[measure(metrics::Scaled<T, 2>)]
#[measure(metrics::Scaled<U, 2>)]
fn distinct<T, U>() -> usize {
    std::mem::size_of::<(T, U)>()
}

#[inline(never)]
#[measure(metrics::Size)]
fn referenced<T>() -> usize {
    std::mem::size_of::<T>()
}

#[inline(never)]
fn eliminated(value: bool) -> bool {
    if false {
        #[measure(metrics::Blocks, name = gone)]
        while std::hint::black_box(value) {}
    }
    value
}

fn main() {
    const FOREIGN: (usize, usize) = (
        measured!(metrics::Size, owner::increment),
        measured!(metrics::Size, owner::convert::<u16>),
    );
    assert!(FOREIGN.0 > 0 && FOREIGN.1 > 0);
    assert_eq!(FOREIGN, (owner::INCREMENT_SIZE, owner::CONVERT_SIZE));
    assert_eq!(FOREIGN, owner::sizes());
    assert_eq!(FOREIGN.0, measured!(metrics::Size, owner::increment));
    assert_eq!(FOREIGN.1, measured!(metrics::Size, owner::convert::<u16>));
    assert_eq!(owner::increment(black_box(2)), 3);
    assert_eq!(owner::convert(black_box(5_u16)), 5);
    assert_eq!(owner::convert(black_box(9_u32)), 9);
    assert!(measured!(metrics::Size, owner::convert::<u32>) > 0);
    assert_eq!(owner::convert_word(black_box(8)), 8);
    assert_eq!(distinct::<u8, u16>(), std::mem::size_of::<(u8, u16)>());
    black_box(measured!(metrics::Size, referenced::<u16>));
    if false {
        black_box(measured!(metrics::Size, referenced::<u64>));
    }
    assert!(eliminated(black_box(true)));
    assert_eq!(measured!(metrics::Blocks, eliminated, gone), 0);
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
    const COUNT: metrics::ByteCount = measured!(metrics::ByteCount, fold::<u32>);
    let from_const = COUNT;
    let from_data = measured!(metrics::ByteCount, fold::<u32>);
    assert_eq!(metrics::ByteCount::dropped(), 0);
    assert_eq!(*from_const.as_ref(), FUNCTION_SIZE);
    assert_eq!(*from_data.as_ref(), FUNCTION_SIZE);
    drop(from_const);
    assert_eq!(metrics::ByteCount::dropped(), FUNCTION_SIZE);
    drop(from_data);
    assert_eq!(metrics::ByteCount::dropped(), 2 * FUNCTION_SIZE);
    type Double<T> = metrics::Scaled<T, 2>;
    const DOUBLE: usize = measured!(Double<u32>, fold::<u32>);
    assert_eq!(DOUBLE, FUNCTION_SIZE * 2);
    assert_eq!(measured!(metrics::Scaled<u32, 3>, fold::<u32>), FUNCTION_SIZE * 3);
    assert_eq!(measured!(Double<u8>, fold::<u32>, scan), LOOP_SIZE * 2);
    assert_eq!(measured!(Double<u16>, fold::<u32>, scan), LOOP_SIZE * 2);
    assert!(BLOCKS > 0);
    assert!(measured!(Bytes, fold::<u8>, scan) > 0);
    assert!(self_read(black_box(10)) > 10);
}
