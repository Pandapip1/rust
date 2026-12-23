//@ check-pass
//@ force-host
//@ no-prefer-dynamic

// A provider crate declares its accumulator and the run-identity statics the final artifact defines.

#![crate_type = "proc-macro"]
#![feature(thread_local)]

extern crate proc_macro;

use std::cell::Cell;

use proc_macro::measurement::{IrRegion, Measurement, Value};

#[measurement]
pub struct Cost;

impl Measurement for Cost {
    type Result = u64;

    fn measure(_region: IrRegion) -> Value {
        Value::Scalar(0)
    }
}

#[measurement_accumulator(Cost)]
#[thread_local]
static ACC: Cell<u64> = Cell::new(0);

unsafe extern "Rust" {
    #[measurement_ir_hash(Cost)]
    safe static IR_HASH: u128;
    #[measurement_triple(Cost)]
    safe static TRIPLE: &'static str;
    #[measurement_min_iteration(Cost, name = Move)]
    safe static MOVE_MIN_ITERATION: u64;
    #[measurement_min_iteration(Cost, name = XMove)]
    safe static XMOVE_MIN_ITERATION: u64;
}

pub fn work() -> u64 {
    ACC.get()
}

pub fn ir_hash() -> u128 {
    IR_HASH
}

pub fn triple() -> &'static str {
    TRIPLE
}

pub fn move_floor() -> (u64, u64) {
    (MOVE_MIN_ITERATION, XMOVE_MIN_ITERATION)
}
