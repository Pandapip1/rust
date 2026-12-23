#![feature(rustc_attrs)]
#![rustc_expected_cgu_reuse(module = "main-root", cfg = "rpass2", kind = "no")]
#![rustc_expected_cgu_reuse(module = "main-reached", cfg = "rpass2", kind = "pre-lto")]
#![rustc_expected_cgu_reuse(module = "main-unreached", cfg = "rpass2", kind = "post-lto")]

fn main() {
    let before = metrics::work();
    root::entry(std::env::args().count());
    unreached::other(std::env::args().count());
    std::hint::black_box(metrics::work().wrapping_sub(before));
}

mod root {
    #[cfg_attr(rpass2, measure(metrics::Cost))]
    #[inline(never)]
    pub fn entry(n: usize) {
        crate::reached::leaf(n);
    }
}

mod reached {
    #[inline(never)]
    pub fn leaf(n: usize) {
        for i in 0..n {
            std::hint::black_box(i);
        }
    }
}

mod unreached {
    #[inline(never)]
    pub fn other(n: usize) {
        for i in 0..n {
            std::hint::black_box(i);
        }
    }
}
