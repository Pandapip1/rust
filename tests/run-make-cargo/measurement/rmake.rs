use std::collections::BTreeMap;
use std::num::NonZeroU64;

use run_make_support::cargo;

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split_whitespace()
        .filter_map(|part| part.split_once('='))
        .find_map(|(name, value)| (name == key).then_some(value))
        .unwrap_or_else(|| panic!("missing {key} in {line}"))
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Case<'a> {
    stage: &'a str,
    unit: &'a str,
    symbol: &'a str,
    function: usize,
    block: usize,
    instruction: usize,
    kind: &'a str,
}

fn cases<'a>(events: &'a str, provider: bool) -> BTreeMap<Case<'a>, Option<(i64, NonZeroU64)>> {
    let marker = if provider { "provider TTI case" } else { "live TTI case" };
    let mut answers = BTreeMap::new();
    for line in events.lines().filter(|line| line.contains(marker)) {
        let case = Case {
            stage: field(line, "stage"),
            unit: field(line, "unit_hex"),
            symbol: field(line, "symbol_hex"),
            function: field(line, "module_index").parse().unwrap(),
            block: field(line, "block").parse().unwrap(),
            instruction: field(line, "instruction").parse().unwrap(),
            kind: field(line, "kind"),
        };
        let raw = field(line, "numerator");
        let scale = field(line, "denominator");
        let value = if field(line, "available").parse::<bool>().unwrap() {
            let n = raw.strip_prefix("Some(").unwrap().strip_suffix(')').unwrap();
            let d = if provider {
                scale.strip_prefix("Some(").unwrap().strip_suffix(')').unwrap()
            } else {
                scale
            };
            Some((n.parse().unwrap(), d.parse().unwrap()))
        } else {
            assert_eq!(raw, "None", "{line}");
            if provider {
                assert_eq!(scale, "None", "{line}");
            }
            None
        };
        if let Some(previous) = answers.insert(case, value) {
            assert_eq!(previous, value, "inconsistent repeated observation in {line}");
        }
    }
    answers
}

fn check_live_costs(events: &str) {
    let emitted = events
        .lines()
        .find(|line| line.contains("codegen_instance(fold::<u32>) emitting_crate=read "))
        .unwrap();
    let symbol = field(emitted, "symbol");
    assert!(!symbol.is_empty(), "{emitted}");
    let symbol_hex: String = symbol.as_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    let live = cases(events, false);
    let public = cases(events, true);
    for (key, value) in &public {
        assert_eq!(live.get(key), Some(value), "public result differs for {key:?}");
    }
    for stage in ["optimized", "before-instruction-selection"] {
        let mut expected = BTreeMap::new();
        for line in events.lines().filter(|line| line.contains("verified live instruction costs")) {
            if field(line, "stage") == stage && field(line, "symbol_hex") == symbol_hex {
                let key = (field(line, "unit_hex"), field(line, "module_index").parse::<usize>().unwrap());
                let queries: usize = field(line, "queries").parse().unwrap();
                assert!(queries > 0 && queries % 4 == 0, "{line}");
                assert!(expected.insert(key, queries).is_none(), "duplicate verification for {line}");
            }
        }
        assert!(!expected.is_empty(), "no live TTI verification for {stage} {symbol} in {events}");
        let mut counts = BTreeMap::new();
        for (key, value) in &live {
            if key.stage == stage && key.symbol == symbol_hex {
                assert_eq!(public.get(key), Some(value), "missing public result for {key:?}");
                *counts.entry((key.unit, key.function)).or_insert(0_usize) += 1;
            }
        }
        assert_eq!(counts, expected, "incomplete live results for {stage} {symbol}");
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
