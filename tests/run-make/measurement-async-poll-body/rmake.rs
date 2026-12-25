//! An async function is measured by its poll body: the function key and a loop key of an
//! `async fn` cover the instructions of the coroutine that runs its body, in const and at run
//! time, under thin and fat LTO.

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
        let name = format!("poll_{lto}");
        measured(rustc().input("local.rs").crate_name(&name).edition("2021").opt().lto(lto)).run();
        run(&name);
    }
}
