fn main() {
    #[measure(metrics::Size, name = scan)]
    while std::hint::black_box(false) {}
    let nested = || {
        #[measure(metrics::Size, name = scan)]
        loop {
            break;
        }
    };
    nested();
}
