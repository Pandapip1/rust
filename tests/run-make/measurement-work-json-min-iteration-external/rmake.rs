//! A call to code outside the program costs only its call instruction in the least iteration
//! cost, so the build lists it beside `min_iteration`: the region, the function that calls it and
//! the callee.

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
    assert!(
        external.iter().any(|call| call["region"] == "lp"
            && call["kind"] == "callee"
            && call["callee"] == "getpid"
            && call["function"].as_str().is_some_and(|function| function.ends_with("root"))),
        "the least iteration of lp calls getpid outside the program: {report}"
    );
}
