#[measure(metrics::Scaled<T, 2>)]
#[measure(metrics::Scaled<U, 2>)]
#[inline(never)]
fn overlap<T, U>() -> usize {
    std::mem::size_of::<(T, U)>()
}

fn main() {
    std::hint::black_box(overlap::<u8, u8>());
}
