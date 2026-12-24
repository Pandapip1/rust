//! A G2 stage enters the final link only through thin or fat LTO, as a pre-optimized module.
//! Linking a crate with stages without that LTO is an error naming the crate, whether the stages
//! are its own or an upstream rlib's.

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
    measured(rustc().input("owner.rs").crate_name("owner").opt()).run();
    measured(
        rustc().input("main.rs").crate_name("main").opt().extern_("owner", rust_lib_name("owner")),
    )
    .run_fail()
    .assert_stderr_contains(
        "crate `owner` has G2 measurement stages, which enter the final LTO as pre-optimized \
         modules; linking it needs `-C lto=thin` or `-C lto=fat`",
    );
    measured(rustc().input("local.rs").crate_name("local").opt())
        .run_fail()
        .assert_stderr_contains(
            "crate `local` has G2 measurement stages, which enter the final LTO as pre-optimized \
             modules; linking it needs `-C lto=thin` or `-C lto=fat`",
        );
}
