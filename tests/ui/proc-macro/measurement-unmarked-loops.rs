//@ build-fail
//@ aux-build: measurement-d2-provider.rs
//@ compile-flags: -C metadata=bin -Z measurement-workspace=measurement_unmarked_loops=bin

// Every unmarked loop a measurement root reaches is an error, whether it is reached by a direct
// call, a `dyn` call, a function pointer or a closure; marked and unreached loops are not.

extern crate measurement_d2_provider as provider;

use std::hint::black_box;

trait Step {
    fn step(&self);
}

struct Dyn;

impl Step for Dyn {
    fn step(&self) {
        while black_box(false) {}
        //~^ ERROR E0807
    }
}

fn direct() {
    while black_box(false) {}
    //~^ ERROR E0807
}

fn pointed() {
    while black_box(false) {}
    //~^ ERROR E0807
}

fn marked() {
    #[measure(provider::Cost, name = scan)]
    while black_box(false) {}
}

fn unreached() {
    while black_box(false) {}
}

fn other_signature(value: u32) -> u32 {
    while black_box(false) {}
    value
}

fn generic(f: impl Fn()) {
    f()
}

#[measure(provider::Cost)]
#[inline(never)]
fn root(step: &dyn Step, pointer: fn(), closure: fn()) {
    direct();
    step.step();
    pointer();
    closure();
    marked();
    generic(|| while black_box(false) {});
    //~^ ERROR E0807
}

fn main() {
    let closure = || while black_box(false) {};
    //~^ ERROR E0807
    root(&Dyn, pointed, closure);
    unreached();
    black_box(other_signature as fn(u32) -> u32);
}
