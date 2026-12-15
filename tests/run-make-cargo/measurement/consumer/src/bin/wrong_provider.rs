fn marked() {
    #[measure(metrics::Size, name = scan)]
    while std::hint::black_box(false) {}
}

fn main() {
    std::hint::black_box(measured!(metrics::Blocks, marked, scan));
}
