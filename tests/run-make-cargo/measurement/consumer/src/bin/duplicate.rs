type Alias = metrics::Size;

fn main() {
    #[measure(Alias, name = scan)]
    loop {
        break;
    }
    #[measure(metrics::Size, name = scan)]
    while std::hint::black_box(false) {}
}
