//@ force-host
//@ no-prefer-dynamic

#![crate_type = "proc-macro"]
#![feature(thread_local)]

extern crate proc_macro;

use std::cell::Cell;

use proc_macro::measurement::{IrRegion, Measurement, Value};

#[measurement(value)]
pub struct Size;

impl Measurement for Size {
    type Result = u64;

    fn measure(_region: IrRegion) -> Value {
        Value::Scalar(0)
    }
}

#[measurement]
//~^ ERROR malformed `measurement` attribute input
pub struct Unnamed;

#[measurement(other)]
//~^ ERROR malformed `measurement` attribute input
pub struct Other;

#[measurement_accumulator(Size)]
//~^ ERROR expected a `block_cost` measurement provider
#[thread_local]
static ACC: Cell<u64> = Cell::new(0);
