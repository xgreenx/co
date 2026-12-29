//! One run on another machine that starts its command several times over the same build, each time with another last word,
//! and tells which of these words the tests noticed.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::Path,
};

use co_core::{
    AsSeen as _,
    CommandRunner,
    Sha,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::away::{
    Git,
    Stays,
};

/// What the machine runs around the command.
const SCRIPT: &str = include_str!("in_turn.sh");
/// How the line begins that stands before what became of the words.
const HEAD: &str = "in turn: ";
/// How the line begins that names the tests which fail anyway.
const LEFT_OUT: &str = "left out ";
/// How the line begins that names a file of which a test ran.
const RAN: &str = "ran ";

/// The words a command gets in turn, and the files it runs on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InTurn {
    /// The tree that takes the place of the commit's.
    pub tree: Sha,
    /// The option whose value they are, such as `--block-prevrandao`.
    pub option: String,
    /// The value that changes nothing.
    pub first: String,
    /// The others.
    pub words: Vec<String>,
    /// What each of them stands for, as its owner reads it; empty from a version that did not name it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// The files of the tests that set the option's value themselves, by their paths in the repository.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<String>,
}

/// Whether the tests noticed a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A test fails with it that passes without.
    Noticed,
    /// Each test ends as it does without.
    Missed,
    /// The tests did not come to their end.
    Unsure,
}

impl InTurn {
    /// The tree of `commit` in `clone`, and the one with the files `laid`, by their paths, in the place of its own.
    pub fn trees(
        runner: &dyn CommandRunner,
        clone: &Path,
        commit: &Sha,
        laid: &BTreeMap<String, String>,
    ) -> Result<(Sha, Sha), Stays> {
        let git = Git::of(clone, runner);
        let tree = git.tree_of(commit)?;
        let laid = git.with(&tree, laid)?;
        Ok((tree, laid))
    }

    /// `command` as the other machine runs it; one for a folder begins with `env -C <folder>`.
    pub(crate) fn command(&self, command: Vec<String>) -> Vec<String> {
        let folder = match command.first().map(String::as_str) {
            Some("env") => 3.min(command.len()),
            _ => 0,
        };
        let mut words = command;
        let own = words.split_off(folder);
        let script = ["bash", "-c", SCRIPT, "in-turn"].map(str::to_owned);
        words.extend(script);
        words.extend([self.option.clone(), self.first.clone()]);
        words.extend(self.words.iter().cloned());
        words.push("--".to_owned());
        words.extend(own);
        words
    }

    /// The tests that fail with the word that changes nothing too, by the `log` of the run: they tell nothing of another.
    pub fn left_out(log: &str) -> Vec<String> {
        let told = log
            .rfind(&format!("\n{HEAD}"))
            .and_then(|from| log.get(from..));
        let mut lines = told.unwrap_or_default().lines();
        let names = lines.find_map(|line| line.strip_prefix(LEFT_OUT));
        let names = names.into_iter().flat_map(|names| names.split('|'));
        names.map(str::to_owned).collect()
    }

    /// Whether a test of `file`, by its path in the project, may have run with the word that changes nothing, by the `log`
    /// of the run: not where others ran and none of it.
    pub fn may_have_run(log: &str, file: &str) -> bool {
        let told = log
            .rfind(&format!("\n{HEAD}"))
            .and_then(|from| log.get(from..));
        let lines = told.unwrap_or_default().lines();
        let mut ran = lines.filter_map(|line| line.strip_prefix(RAN)).peekable();
        ran.peek().is_none() || ran.any(|ran| ran == file)
    }

    /// What became of each word by the `log` of the run; none where it ended before the first of them. A test can print
    /// anything, but nothing of a test comes after the last head.
    pub fn heard(&self, log: &str) -> Option<Vec<Heard>> {
        let from = log.rfind(&format!("\n{HEAD}"))?;
        let mut heard = vec![Heard::Unsure; self.words.len()];
        for line in log.get(from..)?.lines() {
            let Some((number, word)) = line.split_once(' ') else {
                continue;
            };
            let index = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            if let Some(one) = index.and_then(|index| heard.get_mut(index)) {
                *one = match word {
                    "noticed" => Heard::Noticed,
                    "missed" => Heard::Missed,
                    _ => Heard::Unsure,
                };
            }
        }
        Some(heard)
    }
}

/// What forge reports of the tests of each contract, `<file>:<contract>`.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub(crate) struct Suites(BTreeMap<String, Suite>);

#[derive(Debug, Deserialize)]
struct Suite {
    /// By their names, with the types of what they take.
    test_results: BTreeMap<String, TestEnd>,
}

#[derive(Debug, Deserialize)]
struct TestEnd {
    status: Status,
    reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
enum Status {
    Success,
    Failure,
    Skipped,
}

impl Suites {
    /// Each test, by its contract and its name.
    fn tests(&self) -> impl Iterator<Item = (&str, &str, &TestEnd)> {
        self.0.iter().flat_map(|(contract, suite)| {
            let tests = suite.test_results.iter();
            tests.map(|(name, end)| (contract.as_str(), name.as_str(), end))
        })
    }

    fn failed(&self) -> impl Iterator<Item = (&str, &str, &TestEnd)> {
        self.tests()
            .filter(|(.., end)| end.status == Status::Failure)
    }

    /// Whether the test passed.
    fn passed(&self, contract: &str, name: &str) -> bool {
        let suite = self.0.get(contract);
        let end = suite.and_then(|suite| suite.test_results.get(name));
        end.is_some_and(|end| end.status == Status::Success)
    }
}

/// The words of a run in turn as their reports come, the one that changes nothing first.
#[derive(Debug)]
pub(crate) struct Turns {
    /// How many words there are, with that one.
    many: usize,
    /// How many reports came.
    came: usize,
    /// What the first one says; none before it, and where it does not read.
    first: Option<Suites>,
}

impl Turns {
    pub(crate) fn of(many: usize) -> Turns {
        Turns {
            many,
            came: 0,
            first: None,
        }
    }

    /// How many tests ran with the word that changes nothing; none where its report does not read.
    pub(crate) fn ran(&self) -> Option<u64> {
        let ran = |suites: &Suites| {
            let ends = suites.tests();
            let ran = ends.filter(|(.., end)| end.status != Status::Skipped);
            u64::try_from(ran.count()).unwrap_or(u64::MAX)
        };
        self.first.as_ref().map(ran)
    }

    /// Whether no report came yet.
    pub(crate) fn is_new(&self) -> bool {
        self.came == 0
    }

    /// What the log says of the next word, by its report; none where forge gave none that reads.
    pub(crate) fn next(&mut self, suites: Option<Suites>) -> Vec<String> {
        let at = self.came;
        self.came += 1;
        if at == 0 {
            let lines = self.begins(suites.as_ref());
            self.first = suites;
            return lines;
        }
        let heard = match (&self.first, &suites) {
            (Some(first), Some(now)) => {
                let mut failed = now.failed();
                match failed.any(|(contract, name, _)| first.passed(contract, name)) {
                    true => "noticed",
                    false => "missed",
                }
            }
            _ => "unsure",
        };
        vec![format!("{at} {heard}")]
    }

    /// The failures of the first word, then the head of the lines that [`InTurn`] reads.
    fn begins(&self, first: Option<&Suites>) -> Vec<String> {
        let mut lines = Vec::new();
        let (mut known, mut ran) = (BTreeSet::new(), BTreeSet::new());
        if let Some(first) = first {
            for (contract, name, end) in first.failed() {
                let reason = end.reason.as_deref().unwrap_or("no reason").plain();
                lines.push(format!("{contract} {name} failed: {reason}"));
                known.insert(name.split('(').next().unwrap_or(name));
            }
            let run = first
                .tests()
                .filter(|(.., end)| end.status != Status::Skipped);
            ran.extend(run.map(|(contract, ..)| {
                contract.rsplit_once(':').map_or(contract, |(file, _)| file)
            }));
        }
        lines.push(format!("{HEAD}{}", self.many));
        if !known.is_empty() {
            let known: Vec<&str> = known.into_iter().collect();
            lines.push(format!("{LEFT_OUT}{}", known.join("|")));
        }
        lines.extend(ran.into_iter().map(|file| format!("{RAN}{file}")));
        lines
    }
}
