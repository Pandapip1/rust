use run_make_support::cargo;

fn main() {
    cargo().current_dir("consumer").args(["run", "--bin", "read"]).run();
    cargo().current_dir("consumer").args(["check", "--bin", "names"]).run();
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
