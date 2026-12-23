//@ check-pass
//@ force-host
//@ no-prefer-dynamic

// A proc-macro crate that declares a measurement provider may export public root items: they
// form the provider's target interface.

#![crate_type = "proc-macro"]

extern crate proc_macro;

use proc_macro::measurement::{IrRegion, Measurement, Value};

#[measurement(value)]
pub struct Cost;

impl Measurement for Cost {
    type Result = u64;

    fn measure(_region: IrRegion) -> Value {
        Value::Scalar(0)
    }
}

pub fn work() -> u64 {
    0
}
