//! A final artifact linking a block_cost provider writes `<artifact>.work.json`, a top-level
//! array with one object per provider, and defines the provider's `ir_hash` and `triple` data.
//! The file and the run-time accessors agree, the same sources give the same hash and different
//! sources give different hashes.

//@ ignore-cross-compile

use run_make_support::serde_json::Value;
use run_make_support::{
    Rustc, bin_name, dynamic_lib_name, rfs, run, rust_lib_name, rustc, serde_json, target,
};

fn provider() {
    rustc().input("provider.rs").crate_name("metrics").run();
    rustc().input("provider.rs").crate_name("metrics").emit("measurement-interface").run();
}

fn measured(cmd: &mut Rustc) -> &mut Rustc {
    cmd.extern_("metrics", rust_lib_name("metrics"))
        .arg("-Zunstable-options")
        .arg(format!("--extern=measurement,noprelude:metrics={}", dynamic_lib_name("metrics")))
}

fn word_after(output: &str, label: &str) -> String {
    output
        .lines()
        .find_map(|line| line.strip_prefix(label))
        .unwrap_or_else(|| panic!("no `{label}` line in {output}"))
        .trim()
        .to_owned()
}

fn build(name: &str, variant: bool) -> (Value, String) {
    let mut cmd = rustc();
    cmd.input("main.rs").crate_name(name).opt().lto("thin");
    if variant {
        cmd.cfg("variant");
    }
    measured(&mut cmd).run();
    let output = run(name).stdout_utf8();
    let report: Value =
        serde_json::from_str(&rfs::read_to_string(format!("{}.work.json", bin_name(name)))).unwrap();
    (report, output)
}

fn main() {
    provider();
    let (report, output) = build("plain_a", false);
    let providers = report.as_array().expect("work.json is a top-level array");
    assert_eq!(providers.len(), 1, "one object per block_cost provider: {report}");
    let provider = &providers[0];
    assert_eq!(provider["provider"], "metrics::Cost");
    assert_eq!(provider["triple"], target().as_str());
    assert_eq!(word_after(&output, "triple "), target());
    let hash = provider["ir_hash"].as_str().expect("ir_hash is a hex string");
    assert_eq!(hash.len(), 32);
    assert_eq!(hash, word_after(&output, "ir_hash "));
    assert_eq!(word_after(&output, "work "), "true");

    let (again, _) = build("plain_b", false);
    assert_eq!(again[0]["ir_hash"], provider["ir_hash"], "same sources, same hash");

    let (variant, _) = build("variant", true);
    assert_ne!(variant[0]["ir_hash"], provider["ir_hash"], "different IR, different hash");
}
