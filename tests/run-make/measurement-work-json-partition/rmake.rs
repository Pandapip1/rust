//! Each provider object of `<artifact>.work.json` lists the module partition: every post-LTO
//! module with the GUID of each function a root reaches, and the function's name where the
//! module was built in this session.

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
    let partition = report[0]["partition"].as_array().expect("partition is an array");
    assert!(!partition.is_empty());
    let mut root = false;
    for module in partition {
        assert!(module["module"].is_string());
        for function in module["functions"].as_array().expect("functions is an array") {
            let guid = function["guid"].as_str().expect("guid is a hex string");
            assert_eq!(guid.len(), 16);
            let name = function["name"].as_str().expect("a module built now names its functions");
            root |= name.contains("root");
        }
    }
    assert!(root, "the root function is in the partition: {report}");
}
