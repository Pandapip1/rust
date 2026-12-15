fn unmarked() {}

fn main() {
    std::hint::black_box(measured!(metrics::Size, unmarked));
}
