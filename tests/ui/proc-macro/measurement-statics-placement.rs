//@ force-host
//@ no-prefer-dynamic

// Each measurement static attribute applies to one kind of item and takes a name only for
// `measurement_min_iteration`.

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

#[measurement_accumulator(Cost)] //~ ERROR only applies to statics
fn not_a_static() {}

#[measurement_ir_hash(Cost)] //~ ERROR only applies to foreign statics
static LOCAL_IR_HASH: u128 = 0;

#[measurement_accumulator(Cost, name = Move)] //~ ERROR takes no name
#[thread_local]
static ACC: Cell<u64> = Cell::new(0);

unsafe extern "Rust" {
    #[measurement_accumulator(Cost)] //~ ERROR only applies to statics
    safe static FOREIGN_ACC: Cell<u64>;
    #[measurement_triple(Cost, name = Move)] //~ ERROR takes no name
    safe static TRIPLE: &'static str;
    #[measurement_min_iteration(Cost)] //~ ERROR requires `name = <marker>`
    safe static MIN_ITERATION: u64;
}
