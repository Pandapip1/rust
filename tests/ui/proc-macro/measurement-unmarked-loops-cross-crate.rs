//@ build-fail
//@ aux-build: measurement-d2-provider.rs
//@ aux-build: measurement-d2-workspace.rs
//@ aux-build: measurement-d2-outside.rs
//@ compile-flags: -C metadata=bin
//@ compile-flags: -Z measurement-workspace=measurement_unmarked_loops_cross_crate=bin,measurement_d2_workspace=dep

// A workspace dependency encodes the MIR of every function, so its non-generic unmarked loop is
// found from the final artifact; a crate outside the workspace is not checked.

extern crate measurement_d2_outside as outside;
extern crate measurement_d2_provider as provider;
extern crate measurement_d2_workspace as workspace;

#[measure(provider::Cost)]
#[inline(never)]
fn root() {
    workspace::unmarked();
    workspace::marked();
    outside::unmarked::<u8>();
}

fn main() {
    root();
}

//~? ERROR E0807
