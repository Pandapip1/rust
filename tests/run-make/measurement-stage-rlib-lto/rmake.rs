//! An rlib carries each G2 stage as a member object holding the stage's bitcode. A downstream
//! thin or fat LTO reads it from the rlib: the stage is the only definition of the measured
//! function, and the owner's const and runtime reads of its measurement agree.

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
    measured(rustc().input("owner.rs").crate_name("owner").opt()).run();
    for lto in ["thin", "fat"] {
        let name = format!("main_{lto}");
        measured(
            rustc()
                .input("main.rs")
                .crate_name(&name)
                .opt()
                .lto(lto)
                .extern_("owner", rust_lib_name("owner")),
        )
        .run();
        run(&name);
    }
}
