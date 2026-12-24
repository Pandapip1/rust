//@ check-pass
//@ compile-flags: -Z measurement-workspace=
// A build with no workspace member unit (cargo build -p <registry crate>) passes an empty list.

fn main() {}
