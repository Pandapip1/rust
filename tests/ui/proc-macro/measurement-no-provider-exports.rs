//@ force-host
//@ no-prefer-dynamic

// Without a measurement provider, a proc-macro crate still cannot export other public root items.

#![crate_type = "proc-macro"]

pub struct Cost; //~ ERROR: cannot export any items

pub fn work() -> u64 { //~ ERROR: cannot export any items
    0
}
