#![crate_type = "proc-macro"]

extern crate proc_macro;

use proc_macro::measurement::{IrRegion, Measurement, Value};

#[measurement(value)]
pub struct Size;

impl Measurement for Size {
    type Result = usize;

    fn measure(region: IrRegion) -> Value {
        let mut count = 0_u128;
        for snapshot in region.snapshots() {
            for function in snapshot.functions() {
                for block in function.blocks() {
                    count += block.instructions().count() as u128;
                }
            }
        }
        Value::Scalar(count)
    }
}
