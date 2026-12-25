//! Each provider object of `<artifact>.work.json` lists its sites: one per add the compiler
//! placed, with the roots that reach it, every region it covers, the source position and how its
//! cost is made. A callee two roots reach lists both.

//@ ignore-cross-compile

use run_make_support::serde_json::Value;
use run_make_support::{bin_name, dynamic_lib_name, rfs, rust_lib_name, rustc, serde_json};

fn strings(value: &Value) -> Vec<&str> {
    let list = value.as_array().unwrap_or_else(|| panic!("a list: {value}"));
    assert!(!list.is_empty(), "a non-empty list: {value}");
    list.iter().map(|item| item.as_str().unwrap_or_else(|| panic!("a string: {item}"))).collect()
}

fn main() {
    rustc().input("provider.rs").crate_name("metrics").run();
    rustc().input("provider.rs").crate_name("metrics").emit("measurement-interface").run();
    rustc()
        .input("main.rs")
        .crate_name("main")
        .opt()
        .arg("-Cdebuginfo=line-tables-only")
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
    let (mut loop_region, mut leaf_site, mut root_a_site) = (false, false, false);
    for site in sites {
        let roots = strings(&site["root"]);
        assert!(roots.iter().all(|root| root.contains("root_")), "{site}");
        let regions = strings(&site["region"]);
        let file = site["file"].as_str().unwrap_or_else(|| panic!("a file under line tables: {site}"));
        assert!(!file.is_empty(), "{site}");
        assert!(site["line"].as_u64().unwrap() > 0, "{site}");
        let own = file.ends_with("main.rs");
        assert!(["block", "loop", "libc"].contains(&site["kind"].as_str().unwrap()), "{site}");
        assert!(!site["k"].as_str().unwrap().is_empty(), "{site}");
        loop_region |= own && roots.len() == 1 && regions == ["lp"];
        root_a_site |= own && roots.len() == 1 && roots[0].ends_with("root_a");
        leaf_site |= own
            && roots.len() == 2
            && roots.iter().any(|root| root.ends_with("root_a"))
            && roots.iter().any(|root| root.ends_with("root_b"));
    }
    assert!(loop_region, "a site covers the marked loop of one root alone: {report}");
    assert!(root_a_site, "a site belongs to root_a alone: {report}");
    assert!(leaf_site, "a callee both roots reach lists both: {report}");
}
