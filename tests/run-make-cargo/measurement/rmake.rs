use run_make_support::cargo;

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split_whitespace()
        .filter_map(|part| part.split_once('='))
        .find_map(|(name, value)| (name == key).then_some(value))
        .unwrap_or_else(|| panic!("missing {key} in {line}"))
}

fn check_live_costs(events: &str) {
    let emitted = events
        .lines()
        .find(|line| line.contains("codegen_instance(fold::<u32>) emitting_crate=read "))
        .unwrap();
    let symbol = field(emitted, "symbol");
    assert!(!symbol.is_empty(), "{emitted}");
    for stage in ["optimized", "before-instruction-selection"] {
        let verification = events
            .lines()
            .filter(|line| line.contains("verified live instruction costs"))
            .find(|line| field(line, "stage") == stage && field(line, "function") == symbol)
            .unwrap_or_else(|| panic!("no live TTI verification for {stage} {symbol} in {events}"));
        let queries: usize = field(verification, "queries").parse().unwrap();
        assert!(queries > 0 && queries % 4 == 0, "{verification}");
    }
}

fn main() {
    let events = cargo()
        .current_dir("consumer")
        .env(
            "RUSTC_LOG",
            "rustc_codegen_ssa::base=info,rustc_codegen_llvm::measurement_live_tti=info",
        )
        .args(["run", "--bin", "read"])
        .run()
        .stderr_utf8();
    for (instance, emitter) in [
        ("fold::<u32>", "read"),
        ("fold::<u8>", "read"),
        ("self_read", "read"),
        ("referenced::<u16>", "read"),
        ("increment", "owner"),
        ("convert::<u16>", "owner"),
        ("convert::<u32>", "read"),
    ] {
        let event = format!("codegen_instance({instance})");
        assert_eq!(events.matches(&event).count(), 1, "expected one {event} in {events}");
        let emitted = format!("{event} emitting_crate={emitter} crate_id=");
        assert_eq!(events.matches(&emitted).count(), 1, "expected {emitted} in {events}");
    }
    check_live_costs(&events);
    for instance in ["increment", "convert::<u16>"] {
        let imported = format!("codegen_instance(owner::{instance})");
        assert!(!events.contains(&imported), "{events}");
    }
    assert!(!events.contains("codegen_instance(referenced::<u64>)"), "{events}");
    cargo().current_dir("consumer").args(["check", "--bin", "names"]).run();
    let overlap = cargo()
        .current_dir("consumer")
        .args(["build", "--bin", "overlap"])
        .run_fail();
    overlap.assert_stderr_contains("duplicate measurement");
    overlap.assert_stderr_contains("first declared here for this provider");
    for bin in ["missing_function", "missing_loop", "wrong_provider"] {
        cargo()
            .current_dir("consumer")
            .args(["build", "--bin", bin])
            .run_fail()
            .assert_stderr_contains("no matching measurement annotation");
    }
    for (bin, error) in [
        ("invalid_variant", "measurement variant 4294967295 does not exist in target type"),
        ("invalid_bool", "but expected a boolean"),
    ] {
        cargo()
            .current_dir("consumer")
            .args(["build", "--bin", bin])
            .run_fail()
            .assert_stderr_contains(error)
            .assert_stderr_not_contains("internal compiler error")
            .assert_stderr_not_contains("panicked at");
    }
    for (bin, error) in [
        ("duplicate", "duplicate measurement"),
        ("provider", "expected a measurement provider"),
        ("loop_name", "a measured loop requires a name"),
        ("item_name", "only a measured loop takes a name"),
        ("function", "expected a function item"),
    ] {
        cargo()
            .current_dir("consumer")
            .args(["check", "--bin", bin])
            .run_fail()
            .assert_stderr_contains(error);
    }
}
