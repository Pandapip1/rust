//@ force-host
//@ no-prefer-dynamic

// Measurement statics have fixed types, at most one per provider and kind, a thread-local
// accumulator, a real provider and compiler-chosen symbols.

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

pub struct NotAProvider;

#[measurement_accumulator(Cost)]
#[thread_local]
static ACC: Cell<u64> = Cell::new(0);

#[measurement_accumulator(Cost)] //~ ERROR duplicate measurement static
#[thread_local]
static SECOND_ACC: Cell<u64> = Cell::new(0);

#[measurement_accumulator(NotAProvider)] //~ ERROR expected a measurement provider
#[thread_local]
static OTHER_ACC: Cell<u64> = Cell::new(0);

#[measurement_accumulator(Cost)]
//~^ ERROR duplicate measurement static
//~| ERROR must have type `Cell<u64>`, found `Cell<u32>`
#[thread_local]
static NARROW_ACC: Cell<u32> = Cell::new(0);

#[measurement_accumulator(Cost)]
//~^ ERROR duplicate measurement static
//~| ERROR must be `#[thread_local]`
static SHARED_ACC: Cell<u64> = Cell::new(0); //~ ERROR cannot be shared between threads safely

#[measurement_accumulator(Cost)]
//~^ ERROR duplicate measurement static
//~| ERROR must have type `Cell<u64>`, found `u64`
#[thread_local]
static mut PLAIN_ACC: u64 = 0;

unsafe extern "Rust" {
    #[measurement_ir_hash(Cost)] //~ ERROR must have type `u128`, found `u64`
    safe static IR_HASH: u64;
    #[measurement_ir_hash(Cost)] //~ ERROR duplicate measurement static
    safe static SECOND_IR_HASH: u128;
    #[measurement_triple(Cost)] //~ ERROR must have type `&'static str`, found `&'static [u8]`
    safe static TRIPLE: &'static [u8];
    #[measurement_min_iteration(Cost, name = Move)] //~ ERROR must have type `u64`, found `u128`
    safe static MOVE_MIN_ITERATION: u128;
    #[measurement_min_iteration(Cost, name = Move)] //~ ERROR duplicate measurement static
    safe static SECOND_MOVE_MIN_ITERATION: u64;
    #[measurement_min_iteration(Cost, name = XMove)]
    #[link_name = "xmove_floor"]
    //~^^ ERROR the compiler names measurement statics
    safe static XMOVE_MIN_ITERATION: u64;
    #[measurement_triple(Cost<u8>)] //~ ERROR expected a measurement provider
    safe static GENERIC_TRIPLE: &'static str;
}
