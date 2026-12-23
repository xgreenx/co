//! What the log of a finished CI job says of the tests a run would call by name.

use std::sync::LazyLock;

use co_core::NamedTests;
use regex::Regex;

/// A test's result in the output of `cargo nextest`, with colours or without:
/// `PASS [   0.003s] (   1/2924) engine::suite turns::first`.
#[expect(clippy::expect_used, reason = "a literal pattern")]
static RESULT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)\s(PASS|FAIL|TIMEOUT|ABORT|SIG[A-Z]+) \[[^\]>]*\] \([^)]*\) (\S+) (\S+)\s*$").expect("a pattern")
});
/// A terminal's colour.
#[expect(clippy::expect_used, reason = "a literal pattern")]
static COLOUR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*m").expect("a pattern"));

/// The results of the tests a run names, each as `engine::suite turns::first`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    /// Those that passed.
    pub passed: Vec<String>,
    /// Those that did not.
    pub failed: Vec<String>,
}

impl Results {
    /// What `log` says of `tests`; none where it has none of them.
    pub fn of(tests: &NamedTests, log: &str) -> Option<Results> {
        let log = COLOUR.replace_all(log, "");
        let mut results = Results::default();
        for (_, [status, binary, name]) in RESULT.captures_iter(&log).map(|line| line.extract()) {
            let (package, suite) = match binary.split_once("::") {
                Some((package, suite)) => (package, Some(suite)),
                None => (binary, None),
            };
            let asked = package == tests.package && (tests.suite.is_none() || tests.suite.as_deref() == suite);
            if !asked || !tests.names.iter().any(|part| name.contains(part)) {
                continue;
            }
            let list = if status == "PASS" {
                &mut results.passed
            } else {
                &mut results.failed
            };
            let test = format!("{binary} {name}");
            // A summary at the end names a failed test again.
            if !list.contains(&test) {
                list.push(test);
            }
        }
        (results != Results::default()).then_some(results)
    }
}
