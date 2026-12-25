//! A `measurement_min_iteration` name that is no marker on an event path fails the build and
//! names the region.

//@ ignore-cross-compile

use run_make_support::{dynamic_lib_name, rust_lib_name, rustc};

fn main() {
    rustc().input("provider.rs").crate_name("metrics").run();
    rustc().input("provider.rs").crate_name("metrics").emit("measurement-interface").run();
    rustc()
        .input("main.rs")
        .crate_name("main")
        .opt()
        .lto("thin")
        .extern_("metrics", rust_lib_name("metrics"))
        .arg("-Zunstable-options")
        .arg(format!("--extern=measurement,noprelude:metrics={}", dynamic_lib_name("metrics")))
        .run_fail()
        .assert_stderr_contains("nope");
}
