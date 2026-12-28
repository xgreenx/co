//! The runs that a push makes by itself, told from the tests that a member names while they write them.

use super::Cargo;

/// A run of all that its files or crates have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WholeRun {
    /// Clippy, of whatever crates.
    Clippy,
    /// The tests of a file, a crate or the workspace, and none by its name.
    Tests,
}

impl WholeRun {
    /// The one that `command` is; none for a run of tests by their names, and for any other command.
    pub fn of(command: &[String]) -> Option<WholeRun> {
        let has = |options: &[&str]| {
            command.iter().any(|word| {
                let option = word.split_once('=').map_or(word.as_str(), |(own, _)| own);
                options.contains(&option)
            })
        };
        // The first two run nothing, and a push runs no test that its code tells to ignore.
        if has(&["--no-run", "--list", "--ignored"]) {
            return None;
        }
        if let Some(cargo) = Cargo::of(command) {
            let named = |names: &[&str]| names.iter().any(|name| !name.is_empty());
            return match (cargo.verb, &cargo.names[..]) {
                ("clippy", _) => Some(WholeRun::Clippy),
                ("test", names) if !named(names) => Some(WholeRun::Tests),
                ("nextest", ["run", names @ ..]) if !named(names) => {
                    Some(WholeRun::Tests)
                }
                _ => None,
            };
        }
        let starts = |program: &str, verb: &str| {
            command
                .windows(2)
                .take_while(|two| !two[0].starts_with("--"))
                .any(|two| two[0] == program && two[1] == verb)
        };
        let is_whole = starts("forge", "test") && !has(&["--match-test", "--mt"])
            || starts("playwright", "test") && !has(&["-g", "--grep"]);
        is_whole.then_some(WholeRun::Tests)
    }
}
