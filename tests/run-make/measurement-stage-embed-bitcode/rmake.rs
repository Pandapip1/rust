//! An rlib carries its G2 stages as bitcode for the final LTO, which also reads the crate's other
//! modules as bitcode: an rlib with stages built without embedded bitcode is an error.

//@ ignore-cross-compile

use run_make_support::{Rustc, dynamic_lib_name, rust_lib_name, rustc};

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
    measured(rustc().input("owner.rs").crate_name("owner").opt().arg("-Cembed-bitcode=no"))
        .run_fail()
        .assert_stderr_contains(
            "crate `owner` has G2 measurement stages, so its rlib needs `-C embed-bitcode=yes`: \
             the final LTO reads the crate's bitcode",
        );
}
