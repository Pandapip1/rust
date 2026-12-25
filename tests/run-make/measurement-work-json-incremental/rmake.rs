//! An incremental rebuild reuses post-LTO modules from the cache: their functions keep their GUIDs
//! and the hash is unchanged, but the names are absent because no worker built them.

//@ ignore-cross-compile

use run_make_support::serde_json::Value;
use run_make_support::{bin_name, dynamic_lib_name, rfs, rust_lib_name, rustc, serde_json};

fn build() -> Value {
    rustc()
        .input("main.rs")
        .crate_name("main")
        .opt()
        .lto("thin")
        .incremental("incr")
        .extern_("metrics", rust_lib_name("metrics"))
        .arg("-Zunstable-options")
        .arg(format!("--extern=measurement,noprelude:metrics={}", dynamic_lib_name("metrics")))
        .run();
    serde_json::from_str(&rfs::read_to_string(format!("{}.work.json", bin_name("main")))).unwrap()
}

fn guids(report: &Value) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for module in report[0]["partition"].as_array().unwrap() {
        for function in module["functions"].as_array().unwrap() {
            all.push((
                module["module"].as_str().unwrap().to_owned(),
                function["guid"].as_str().unwrap().to_owned(),
            ));
        }
    }
    all.sort();
    all
}

fn main() {
    rustc().input("provider.rs").crate_name("metrics").run();
    rustc().input("provider.rs").crate_name("metrics").emit("measurement-interface").run();
    let first = build();
    let second = build();
    assert_eq!(first[0]["ir_hash"], second[0]["ir_hash"]);
    assert_eq!(guids(&first), guids(&second));
    let unnamed = |report: &Value| {
        report[0]["partition"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|module| module["functions"].as_array().unwrap())
            .filter(|function| function.get("name").is_none())
            .count()
    };
    assert_eq!(unnamed(&first), 0, "every module of a clean build is built now");
    assert!(unnamed(&second) > 0, "a reused module has no names: {second}");
}
