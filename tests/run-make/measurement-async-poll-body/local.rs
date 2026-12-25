use std::future::Future;
use std::hint::black_box;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

#[inline(never)]
#[measure(metrics::Size)]
async fn fold(input: &[u32]) -> u32 {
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
    assert!(SCAN > 0, "the loop of the poll body has instructions");
    assert!(
        SCAN < FUNCTION,
        "the async function measures its poll body: {SCAN} against {FUNCTION}"
    );
    assert_eq!(black_box(measured!(metrics::Size, fold)), FUNCTION);
    assert_eq!(black_box(measured!(metrics::Size, fold, scan)), SCAN);
    let mut future = pin!(fold(black_box(&[1, 2, 3])));
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(future.as_mut().poll(&mut cx), Poll::Ready(6));
}
