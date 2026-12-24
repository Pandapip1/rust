//@ build-fail
//@ aux-build: e0807-provider.rs
//@ compile-flags: -C metadata=m -Z measurement-workspace=E0807=m

extern crate e0807_provider as workcost;

#[measure(workcost::Cost)]
#[inline(never)]
fn route() {
    while std::hint::black_box(false) {}
    //~^ ERROR E0807
}

fn main() {
    route();
}
