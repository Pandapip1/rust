//! The allocator shim module is priced and summarized like every other module, so a loop that
//! allocates has no shim among the calls outside the program: only the libc it ends in may be.

//@ ignore-cross-compile

use run_make_support::serde_json::Value;
use run_make_support::{bin_name, dynamic_lib_name, rfs, rust_lib_name, rustc, serde_json};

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
        .run();
    let report: Value =
        serde_json::from_str(&rfs::read_to_string(format!("{}.work.json", bin_name("main"))))
            .unwrap();
    assert!(report[0]["min_iteration"]["lp"].as_u64().is_some(), "{report}");
    let external = report[0]["min_iteration_external"]
        .as_array()
        .expect("min_iteration_external is an array");
    for call in external {
        let callee = call["callee"].as_str().unwrap();
        assert!(
            !["__rust_", "__rg_", "__rdl_", "__rde_"].iter().any(|prefix| callee.starts_with(prefix)),
            "an allocator shim is part of the program, not outside it: {report}"
        );
    }
}
