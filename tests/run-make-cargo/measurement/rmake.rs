use run_make_support::cargo;

fn main() {
    let events = cargo()
        .current_dir("consumer")
        .env("RUSTC_LOG", "rustc_codegen_ssa::base=info")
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
