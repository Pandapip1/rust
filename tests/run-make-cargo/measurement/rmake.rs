use run_make_support::cargo;

fn main() {
    let events = cargo()
        .current_dir("consumer")
        .env("RUSTC_LOG", "rustc_codegen_ssa::base=info")
        .args(["run", "--bin", "read"])
        .run()
        .stderr_utf8();
    for instance in ["fold::<u32>", "fold::<u8>", "self_read", "referenced::<u16>"] {
        let event = format!("codegen_instance({instance})");
        assert_eq!(events.matches(&event).count(), 1, "expected one {event} in {events}");
    }
    for instance in ["increment", "convert::<u16>"] {
        let local = format!("codegen_instance({instance})");
        let imported = format!("codegen_instance(owner::{instance})");
        assert_eq!(events.matches(&local).count(), 1, "{events}");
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
