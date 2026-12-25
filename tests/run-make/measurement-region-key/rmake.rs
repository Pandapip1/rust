//! A region key shows its provider only the instructions of that region: the loop of a measured
//! function and the function itself, both of one instance, measure differently, in const and at
//! run time, under thin and fat LTO.

//@ ignore-cross-compile

use run_make_support::{Rustc, dynamic_lib_name, run, rust_lib_name, rustc};

fn measured(cmd: &mut Rustc) -> &mut Rustc {
    cmd.extern_("metrics", rust_lib_name("metrics"))
        .arg("-Zunstable-options")
        .arg(format!("--extern=measurement,noprelude:metrics={}", dynamic_lib_name("metrics")))
}

fn main() {
    rustc().input("provider.rs").crate_name("metrics").run();
    rustc().input("provider.rs").crate_name("metrics").emit("measurement-interface").run();
    for lto in ["thin", "fat"] {
        let name = format!("region_{lto}");
        measured(rustc().input("local.rs").crate_name(&name).opt().lto(lto)).run();
        run(&name);
    }
}
