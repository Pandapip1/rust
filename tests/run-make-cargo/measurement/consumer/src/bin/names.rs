#[deny(unreachable_code)]
#[measure(metrics::Size)]
#[inline(never)]
fn never() -> ! {
    #[measure(metrics::Blocks, name = spin)]
    loop {
        std::hint::spin_loop();
    }
}

#[measure(metrics::Size)]
#[inline(never)]
async fn suspended() -> u32 {
    #[measure(metrics::Blocks, name = finish)]
    loop {
        break std::future::ready(7).await;
    }
}

fn main() {
    std::hint::black_box(never as fn() -> !);
    drop(suspended());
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
