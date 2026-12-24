//! An artifact that links no block_cost provider writes no `<artifact>.work.json`.

//@ ignore-cross-compile

use run_make_support::path_helpers::path;
use run_make_support::{bin_name, rustc};

fn main() {
    rustc().input("main.rs").crate_name("plain").opt().lto("thin").run();
    assert!(path(bin_name("plain")).exists());
    assert!(!path(format!("{}.work.json", bin_name("plain"))).exists());
}
