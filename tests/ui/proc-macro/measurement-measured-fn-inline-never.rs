//@ check-fail
//@ aux-build: measurement-d2-provider.rs

extern crate measurement_d2_provider as provider;

#[measure(provider::Cost)]
//~^ ERROR a measured function must be `#[inline(never)]`
fn root() {}

#[measure(provider::Cost)]
#[inline]
//~^^ ERROR a measured function must be `#[inline(never)]`
fn hinted() {}

#[measure(provider::Cost)]
#[inline(never)]
fn kept() {}

fn main() {
    root();
    hinted();
    kept();
}
