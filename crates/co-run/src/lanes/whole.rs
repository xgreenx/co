//! The runs that a push makes by itself, told from the tests that a member names while they write them.

use std::fmt;

use super::Cargo;

/// A run of all that its files or crates have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WholeRun {
    /// Clippy, of whatever crates.
    Clippy,
    /// The Rust tests of a file, a crate or the workspace, and none by its name.
    Cargo,
    /// The tests of contracts, and none by its name.
    Forge,
    /// The browser tests of a file or of all, and none by its name.
    Playwright,
    /// Another command, word for word as the push has it.
    Step,
}

impl fmt::Display for WholeRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WholeRun::Clippy => "Clippy",
            WholeRun::Cargo | WholeRun::Forge | WholeRun::Playwright => "the tests",
            WholeRun::Step => "this command",
        })
    }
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
                ("test", names) if !named(names) => Some(WholeRun::Cargo),
                ("llvm-cov", ["test" | "nextest", names @ ..] | names)
                | ("nextest", ["run", names @ ..])
                    if !named(names) =>
                {
                    Some(WholeRun::Cargo)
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
        if starts("forge", "test") && !has(&["--match-test", "--mt"]) {
            Some(WholeRun::Forge)
        } else if starts("playwright", "test") && !has(&["-g", "--grep"]) {
            Some(WholeRun::Playwright)
        } else {
            None
        }
    }

    /// The one that `command` is of those that a push with `steps` makes.
    pub fn within(command: &[String], steps: &[Vec<Vec<String>>]) -> Option<WholeRun> {
        let mut each = steps.iter().flatten();
        match WholeRun::of(command) {
            Some(whole) => each
                .any(|step| WholeRun::of(step) == Some(whole))
                .then_some(whole),
            None => each.any(|step| step == command).then_some(WholeRun::Step),
        }
    }

    /// How a member starts by hand what they work on, in a sentence.
    pub fn by_name(self) -> &'static str {
        match self {
            WholeRun::Clippy => {
                "`co run add -- cargo check --workspace --all-targets` says whether it compiles"
            }
            WholeRun::Cargo => {
                "A test that you write starts by its name: `co run add -- cargo test --workspace --test <file> <name>`"
            }
            WholeRun::Forge => {
                "A test that you write starts by its name: `co run add -- forge test --match-test <name>`"
            }
            WholeRun::Playwright => {
                "A test that you write starts by its name: `co run add -- npx playwright test <file> -g \"<name>\"`"
            }
            WholeRun::Step => "The same program starts by hand with other words",
        }
    }
}
