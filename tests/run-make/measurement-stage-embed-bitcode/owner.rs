#![crate_type = "rlib"]

#[inline(never)]
#[measure(metrics::Size)]
pub fn increment(value: usize) -> usize {
    value.wrapping_add(1)
}

pub const INCREMENT_SIZE: usize = measured!(metrics::Size, increment);

#[inline(never)]
pub fn runtime_size() -> usize {
    measured!(metrics::Size, increment)
}
