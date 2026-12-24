//! A crate measuring its own function links that function's G2 stage through its own thin or fat
//! LTO, and a const read and a runtime read of the measurement give the same value.

//@ ignore-cross-compile

use run_make_support::{Rustc, dynamic_lib_name, run, rust_lib_name, rustc};

fn provider() {
    rustc().input("provider.rs").crate_name("metrics").run();
    rustc().input("provider.rs").crate_name("metrics").emit("measurement-interface").run();
}

fn measured(cmd: &mut Rustc) -> &mut Rustc {
    cmd.extern_("metrics", rust_lib_name("metrics"))
        .arg("-Zunstable-options")
        .arg(format!("--extern=measurement,noprelude:metrics={}", dynamic_lib_name("metrics")))
}

fn main() {
    provider();
    for lto in ["thin", "fat"] {
        let name = format!("local_{lto}");
        measured(rustc().input("local.rs").crate_name(&name).opt().lto(lto)).run();
        run(&name);
    }
}
