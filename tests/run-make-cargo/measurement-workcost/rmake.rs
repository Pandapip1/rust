//! End to end through Cargo: a workspace with a block_cost provider and a consumer builds with
//! thin LTO, the artifact writes `<artifact>.work.json`, the run-time accessors agree with it,
//! and an unmarked loop a root reaches fails the build with E0807 and its position.

use run_make_support::serde_json::{self, Value};
use run_make_support::{cargo, rfs, run};

fn after<'a>(output: &'a str, label: &str) -> &'a str {
    output
        .lines()
        .find_map(|line| line.strip_prefix(label))
        .unwrap_or_else(|| panic!("no `{label}` line in {output}"))
        .trim()
}

fn main() {
    cargo().args(["build", "--release", "--bin", "consumer"]).run();
    let report: Value =
        serde_json::from_str(&rfs::read_to_string("target/release/consumer.work.json")).unwrap();
    let providers = report.as_array().expect("work.json is a top-level array");
    assert_eq!(providers.len(), 1, "{report}");
    assert_eq!(providers[0]["provider"], "metrics::Cost");
    let output = run("target/release/consumer").stdout_utf8();
    assert_eq!(providers[0]["ir_hash"], after(&output, "ir_hash "));
    assert_eq!(providers[0]["triple"], after(&output, "triple "));
    assert_eq!(after(&output, "work "), "true");
    assert!(
        providers[0]["sites"]
            .as_array()
            .unwrap()
            .iter()
            .any(|site| site["region"] == serde_json::json!(["lp"])),
        "{report}"
    );

    let failure = cargo()
        .args(["build", "--release", "--bin", "unmarked", "--message-format=json"])
        .run_fail();
    let codes: Vec<String> = failure
        .stdout_utf8()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|message| message["message"]["code"]["code"].as_str().map(str::to_owned))
        .collect();
    assert!(codes.iter().any(|code| code == "E0807"), "{codes:?}");
    failure.assert_stdout_contains("unmarked.rs");
}
