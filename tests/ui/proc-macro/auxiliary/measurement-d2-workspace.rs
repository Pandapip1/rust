//@ no-prefer-dynamic
//@ compile-flags: -C metadata=dep -Z measurement-workspace=measurement_d2_workspace=dep
//@ aux-build: measurement-d2-provider.rs

#![crate_type = "rlib"]

extern crate measurement_d2_provider as provider;

use std::hint::black_box;

pub fn unmarked() {
    while black_box(false) {}
}

pub fn marked() {
    #[measure(provider::Cost, name = scan)]
    while black_box(false) {}
}
