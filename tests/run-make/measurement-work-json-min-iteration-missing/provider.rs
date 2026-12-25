#![crate_type = "proc-macro"]
#![feature(thread_local)]

extern crate proc_macro;

use std::cell::Cell;

use proc_macro::measurement::{BlockCost, IrBlock};

#[measurement(block_cost)]
pub struct Cost;

impl BlockCost for Cost {
    fn block_cost(block: IrBlock<'_>) -> u64 {
        block.instructions().count() as u64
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
    #[measurement_min_iteration(Cost, name = nope)]
    safe static MIN_ITERATION: u64;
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

pub fn min_iteration() -> u64 {
    MIN_ITERATION
}
