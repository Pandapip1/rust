//@ no-prefer-dynamic

#![crate_type = "rlib"]

use std::hint::black_box;

pub fn unmarked<T>() {
    while black_box(false) {}
}
