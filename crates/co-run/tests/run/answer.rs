//! What a CI job's log says of the tests a run names.

use co_core::NamedTests;
use co_run::Results;

const LOG: &str = "\
2026-01-01T10:00:00.1Z \u{1b}[32;1m        PASS\u{1b}[0m [   0.003s] (   1/5) \u{1b}[35;1mengine::suite\u{1b}[0m \u{1b}[36mturns\u{1b}[0m\u{1b}[36m::\u{1b}[0m\u{1b}[34;1mfirst\u{1b}[0m
2026-01-01T10:00:00.2Z         PASS [   0.003s] (   2/5) wheel::suite turns::first
2026-01-01T10:00:00.3Z         SLOW [> 60.000s] (   3/5) engine::suite turns::slow
2026-01-01T10:00:00.4Z         FAIL [  61.003s] (   3/5) engine::suite turns::slow
2026-01-01T10:00:00.5Z     running 1 test, PASS or FAIL
2026-01-01T10:00:00.6Z      TIMEOUT [ 120.000s] (   4/5) engine stops
2026-01-01T10:00:00.7Z         PASS [   0.001s] (   5/5) engine::suite other
2026-01-01T10:00:00.8Z         FAIL [  61.003s] (   3/5) engine::suite turns::slow
";

fn tests(names: &[&str]) -> NamedTests {
    NamedTests {
        package: "engine".to_owned(),
        suite: None,
        names: names.iter().map(|name| (*name).to_owned()).collect(),
    }
}

/// Break: compare the binary's whole name with the crate's, or leave the colours in.
#[test]
fn the_named_tests_of_the_crate_count_once_each() {
    let results = Results::of(&tests(&["turns", "stops"]), LOG).expect("results");
    assert_eq!(results.passed, ["engine::suite turns::first"]);
    assert_eq!(results.failed, ["engine::suite turns::slow", "engine stops"]);
    let of_the_suite = NamedTests {
        suite: Some("suite".to_owned()),
        ..tests(&["stops"])
    };
    assert_eq!(Results::of(&of_the_suite, LOG), None);
}

#[test]
fn a_log_without_the_named_tests_says_nothing() {
    assert_eq!(Results::of(&tests(&["only_on_macos"]), LOG), None);
}
