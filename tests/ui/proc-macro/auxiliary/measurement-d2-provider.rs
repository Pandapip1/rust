//@ no-prefer-dynamic
//@ compile-flags: --crate-type proc-macro --emit=measurement-interface

extern crate proc_macro;

use proc_macro::measurement::{BlockCost, IrBlock};

#[measurement(block_cost)]
pub struct Cost;

impl BlockCost for Cost {
    fn block_cost(_block: IrBlock) -> u64 {
        0
    }
}
