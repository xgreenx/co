//! `lanes.toml`: what the machine's one queue of builds and tests may start, and how.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::refusal::Refusal;
use crate::subject::Repo;

/// What the queue may start, which reasons go ahead of the others, and how each repository's runs start.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lanes {
    programs: Vec<Program>,
    #[serde(default)]
    front: BTreeMap<String, Front>,
    #[serde(default)]
    repo: BTreeMap<Repo, RepoRun>,
}

/// A program the queue may start, with the first word after it where it needs one: `cargo test`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
struct Program(Vec<String>);

impl From<String> for Program {
    fn from(listed: String) -> Program {
        Program(listed.split_whitespace().map(str::to_owned).collect())
    }
}

impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join(" "))
    }
}

/// A reason to go ahead of the runs that wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Front {
    /// Whether nothing runs beside it.
    #[serde(default)]
    pub alone: bool,
}

/// How a repository's runs start.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoRun {
    /// The script that lays out the tree and runs the command, in the company's checkout.
    run: PathBuf,
}

/// Which runs take turns with each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    /// Tests of one crate called by name, or the check of one crate.
    Short,
    /// Every other run.
    Main,
}

impl fmt::Display for Lane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Lane::Short => "short",
            Lane::Main => "main",
        })
    }
}

/// The options of `cargo test` and of a test program whose value is the next word.
const VALUED: &[&str] = &[
    "--manifest-path",
    "--target-dir",
    "--lockfile-path",
    "--artifact-dir",
    "--exclude",
    "--test",
    "--bin",
    "--example",
    "--bench",
    "--features",
    "-F",
    "--target",
    "--profile",
    "-j",
    "--jobs",
    "--color",
    "--message-format",
    "--test-threads",
    "--skip",
    "--format",
    "--logfile",
    "--config",
    "-Z",
];

impl Lane {
    /// The lane of a command.
    pub fn of(command: &[String]) -> Lane {
        match command {
            [cargo, verb, rest @ ..] if cargo == "cargo" => Lane::of_cargo(verb, rest),
            _ => Lane::Main,
        }
    }

    fn of_cargo(verb: &str, rest: &[String]) -> Lane {
        let (mut crates, mut names) = (0, 0);
        let mut words = rest.iter().map(String::as_str);
        while let Some(word) = words.next() {
            match word {
                "--workspace" | "--all" => return Lane::Main,
                "-p" | "--package" => {
                    words.next();
                    crates += 1;
                }
                _ if word.starts_with("-p") || word.starts_with("--package=") => crates += 1,
                _ if VALUED.contains(&word) => drop(words.next()),
                _ if word.starts_with('-') => {}
                _ => names += 1,
            }
        }
        match verb {
            "check" if crates == 1 => Lane::Short,
            "test" if crates == 1 && names > 0 => Lane::Short,
            _ => Lane::Main,
        }
    }
}

impl Lanes {
    /// Refuses a command the settings do not list, by its program and first word.
    pub fn admits(&self, command: &[String]) -> Result<(), Refusal> {
        if self
            .programs
            .iter()
            .any(|program| !program.0.is_empty() && command.starts_with(&program.0))
        {
            return Ok(());
        }
        let known: Vec<String> = self.programs.iter().map(Program::to_string).collect();
        let asked = command.iter().take(2).map(String::as_str).collect::<Vec<_>>().join(" ");
        Err(Refusal::new(format!(
            "the queue does not start `{asked}`; it starts: {}",
            known.join(", ")
        )))
    }

    /// How a run with this reason goes ahead of the others.
    pub fn front(&self, reason: &str) -> Result<Front, Refusal> {
        self.front.get(reason).copied().ok_or_else(|| {
            let known: Vec<&str> = self.front.keys().map(String::as_str).collect();
            Refusal::new(format!(
                "`{reason}` is no reason to go ahead; the reasons: {}",
                known.join(", ")
            ))
        })
    }

    /// The script that starts the runs of `repo`, relative to the company's checkout; none runs them in their clone.
    pub fn script(&self, repo: &Repo) -> Option<&PathBuf> {
        self.repo.get(repo).map(|repo| &repo.run)
    }
}
