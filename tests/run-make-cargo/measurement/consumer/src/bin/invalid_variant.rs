#[inline(never)]
#[measure(metrics::BadVariant)]
fn observed(x: u32) -> u32 {
    x.wrapping_add(1)
}

const RESULT: Option<u8> = measured!(metrics::BadVariant, observed);

fn main() {
    std::hint::black_box((observed(4), RESULT));
}
