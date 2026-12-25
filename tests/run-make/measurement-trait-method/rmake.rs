//! `#[measure]` on a required trait method applies to every implementation through trait
//! selection: each impl's method is measured under the trait's annotation, in const and at run
//! time. Annotating an implementing method as well is an overlap error.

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
    measured(rustc().input("local.rs").crate_name("trait_method").opt()).run();
    run("trait_method");
    measured(rustc().input("overlap.rs").crate_name("overlap"))
        .run_fail()
        .assert_stderr_contains("overlaps the `#[measure]` of the trait method it implements");
}
