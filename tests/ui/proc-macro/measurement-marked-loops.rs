//@ build-pass
//@ aux-build: measurement-d2-provider.rs
//@ compile-flags: -C metadata=bin -Z measurement-workspace=measurement_marked_loops=bin

// Marked loops on every path from a root, and unmarked loops no root reaches, build.

extern crate measurement_d2_provider as provider;

use std::hint::black_box;

trait Step {
    fn step(&self);
}

struct Dyn;

impl Step for Dyn {
    fn step(&self) {
        #[measure(provider::Cost, name = step)]
        while black_box(false) {}
    }
}

fn pointed() {
    #[measure(provider::Cost, name = pointed)]
    while black_box(false) {}
}

fn unreached() {
    while black_box(false) {}
}

#[measure(provider::Cost)]
#[inline(never)]
fn root(step: &dyn Step, pointer: fn()) {
    #[measure(provider::Cost, name = own)]
    while black_box(false) {}
    step.step();
    pointer();
}

fn main() {
    root(&Dyn, pointed);
    unreached();
}
