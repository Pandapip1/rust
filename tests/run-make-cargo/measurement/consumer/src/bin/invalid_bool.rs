#[inline(never)]
#[measure(metrics::BadBool)]
fn observed(x: u32) -> u32 {
    x.wrapping_add(1)
}

const RESULT: bool = measured!(metrics::BadBool, observed);

fn main() {
    std::hint::black_box((observed(4), RESULT));
}
