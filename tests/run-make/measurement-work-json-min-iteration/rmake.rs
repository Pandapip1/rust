//! The final artifact defines each `measurement_min_iteration` static and lists it in the
//! provider object as `min_iteration`. No source iteration of the marked loop costs less than it.

//@ ignore-cross-compile

use run_make_support::serde_json::Value;
use run_make_support::{
    bin_name, dynamic_lib_name, rfs, run_with_args, rust_lib_name, rustc, serde_json,
};

fn number_after(output: &str, label: &str) -> u64 {
    output
        .lines()
        .find_map(|line| line.strip_prefix(label))
        .unwrap_or_else(|| panic!("no `{label}` line in {output}"))
        .trim()
        .parse()
        .unwrap()
}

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
    let floor = report[0]["min_iteration"]["lp"].as_u64().expect("min_iteration lists lp");
    assert!(floor > 0, "{report}");
    let few = run_with_args("main", &["a"]).stdout_utf8();
    let many = run_with_args("main", &["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"])
        .stdout_utf8();
    assert_eq!(number_after(&few, "min "), floor);
    assert_eq!(number_after(&many, "min "), floor);
    let (few_work, many_work) = (number_after(&few, "work "), number_after(&many, "work "));
    let (few_n, many_n) = (2, 12);
    assert!(
        (many_work - few_work) / (many_n - few_n) >= floor,
        "an iteration costs at least the floor {floor}: {few_work} for {few_n}, {many_work} for {many_n}"
    );
}
