//! Incremental thin LTO reuses a post-LTO object only while the measurement adds placed in it
//! would be the same. Two builds differ only in a root: the module the new root reaches must be
//! optimized again although its own IR is unchanged, and a module it does not reach is reused.

//@ ignore-cross-compile

use run_make_support::{dynamic_lib_name, rust_lib_name, rustc};

fn main() {
    rustc().input("provider.rs").crate_name("metrics").run();
    rustc().input("provider.rs").crate_name("metrics").emit("measurement-interface").run();
    for pass in ["rpass1", "rpass2"] {
        rustc()
            .input("main.rs")
            .crate_name("main")
            .cfg(pass)
            .opt()
            .lto("thin")
            .incremental("incr")
            .arg("-Zquery-dep-graph")
            .arg("-Zhuman-readable-cgu-names")
            .extern_("metrics", rust_lib_name("metrics"))
            .arg("-Zunstable-options")
            .arg(format!("--extern=measurement,noprelude:metrics={}", dynamic_lib_name("metrics")))
            .run();
    }
}
