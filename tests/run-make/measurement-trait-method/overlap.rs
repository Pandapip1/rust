trait Work {
    #[measure(metrics::Size)]
    fn run(&self) -> u32;
}

struct Sum;

impl Work for Sum {
    #[measure(metrics::Size)]
    fn run(&self) -> u32 {
        1
    }
}

fn main() {
    Sum.run();
}
