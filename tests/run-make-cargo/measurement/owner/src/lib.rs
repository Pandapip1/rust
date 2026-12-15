#[inline(never)]
#[measure(metrics::Size)]
pub fn increment(value: usize) -> usize {
    value.wrapping_add(1)
}

#[inline(never)]
#[measure(metrics::Size)]
pub fn convert<T: Into<u64>>(value: T) -> u64 {
    value.into()
}

pub const INCREMENT_SIZE: usize = measured!(metrics::Size, increment);
pub const CONVERT_SIZE: usize = measured!(metrics::Size, convert::<u16>);

pub fn sizes() -> (usize, usize) {
    (measured!(metrics::Size, increment), measured!(metrics::Size, convert::<u16>))
}

pub fn convert_word(value: u16) -> u64 {
    convert(value)
}
