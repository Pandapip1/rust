//! Each provider object of `<artifact>.work.json` lists its sites: one per add the compiler
//! placed, with the root, every region it covers, the source position and how its cost is made.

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
    let sites = report[0]["sites"].as_array().expect("sites is an array");
    assert!(!sites.is_empty());
    let mut loop_region = false;
    for site in sites {
        assert!(site["root"].as_str().unwrap().contains("root"), "{site}");
        let regions = site["region"].as_array().expect("region is a list");
        assert!(!regions.is_empty() && regions.iter().all(Value::is_string), "{site}");
        assert!(site["file"].as_str().unwrap().ends_with("main.rs"), "{site}");
        assert!(site["line"].as_u64().unwrap() > 0, "{site}");
        assert!(["block", "loop", "libc"].contains(&site["kind"].as_str().unwrap()), "{site}");
        assert!(!site["k"].as_str().unwrap().is_empty(), "{site}");
        loop_region |= regions.len() == 1 && regions[0] == "lp";
    }
    assert!(loop_region, "a site covers the marked loop alone: {report}");
}
