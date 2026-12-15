const NUMBER: u32 = 42;

fn main() {
    let _ = measured!(metrics::Size, NUMBER);
}
