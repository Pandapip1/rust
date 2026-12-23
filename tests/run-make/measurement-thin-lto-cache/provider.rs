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

pub fn work() -> u64 {
    ACC.get()
}
