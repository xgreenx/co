//! The trials of a change in one run on another machine: the change is tested as it is, then once without each rule that a
//! trial takes out, over the same build, and the answer names the test that notices each.
//!
//! Where one job of the machine ends before the last trial, the next gets those that have no answer in the log yet.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    iter,
};

use co_core::Sha;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    away::{
        Git,
        Stays,
    },
    picked::PickedTests,
};

/// What the machine runs around the command.
const SCRIPT: &str = include_str!("trials.sh");
/// The folder of the sent files where the trials lie. The script takes it away before a test starts.
pub(crate) const LAID: &str = ".co-trials";
/// How the line begins that stands before what became of the trials.
const HEAD: &str = "trials: ";
/// How many tests that are not known a line names.
const NAMED: usize = 5;
/// Where the digests of the tests stand among the words that [`Nextest`](crate::away) gives.
const DIGESTS: usize = 5;

/// A change without one of its rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trial {
    /// What its author calls it.
    pub name: String,
    /// The files, as a tree of git.
    pub tree: Sha,
    /// The tests that can notice it, no name where no known test reaches what it takes out; none where no list tells them, and
    /// every test runs that the command names.
    pub tests: Option<BTreeSet<String>>,
    /// The tests of which it is not known whether they can, since each starts its own program and nothing tells what that
    /// runs.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub untold: BTreeSet<String>,
    /// The likely ones among them, which run ahead of the others: by their names, where no list tells the tests without the
    /// modules around them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub likely: BTreeSet<String>,
}

/// Tests that start their own program where nothing tells what that runs, in a clause that names the first of them.
#[derive(Clone, Copy, Debug)]
pub struct OwnStarts<'t>(pub &'t BTreeSet<String>);

impl fmt::Display for OwnStarts<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let named: Vec<String> = self
            .0
            .iter()
            .take(NAMED)
            .map(|test| format!("`{test}`"))
            .collect();
        f.write_str(&named.join(", "))?;
        match self.0.len().saturating_sub(NAMED) {
            0 => {}
            more => write!(f, " and {more} more")?,
        }
        let does = if self.0.len() == 1 {
            "starts its"
        } else {
            "start their"
        };
        write!(f, " {does} own program, and nothing tells what that runs")
    }
}

/// What became of a trial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tried {
    /// This test fell.
    Fell(String),
    /// Each of its tests passed, and so many more of them are not built on that machine.
    Held(usize),
    /// No known test reaches what it takes out.
    Unreached,
    /// It does not compile, by this error.
    Unbuilt(String),
    /// Its tests did not end in five minutes.
    Endless,
    /// Its tests came to no end that says something; the last line they said.
    Unsure(String),
    /// The machine has not told of it.
    Untold,
}

impl fmt::Display for Tried {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Tried::Fell(test) => write!(f, "`{test}` fell"),
            Tried::Held(0) => f.write_str("no test fell"),
            Tried::Held(unbuilt) => {
                write!(f, "no test fell; {unbuilt} more are not built on Linux")
            }
            Tried::Unreached => f.write_str("no known test reaches it"),
            Tried::Unbuilt(error) => write!(f, "it does not compile: {error}"),
            Tried::Endless => f.write_str(
                "its tests had not ended after 5 minutes: they take longer, or one never ends",
            ),
            Tried::Unsure(said) => write!(f, "no answer: {said}"),
            Tried::Untold => f.write_str("no answer"),
        }
    }
}

/// The trials of a run with what became of each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trials<'t>(Vec<(&'t Trial, Tried)>);

impl Trials<'_> {
    /// Whether a test fell for each.
    pub fn hold(&self) -> bool {
        self.0
            .iter()
            .all(|(_, tried)| matches!(tried, Tried::Fell(_)))
    }

    /// Whether the machine told of one at least: the tests passed on the change as it is.
    pub fn is_told(&self) -> bool {
        let unsaid = [Tried::Untold, Tried::Unreached];
        self.0.iter().any(|(_, tried)| !unsaid.contains(tried))
    }

    fn untold(&self) -> impl Iterator<Item = &Trial> {
        let untold = self.0.iter().filter(|(_, tried)| *tried == Tried::Untold);
        untold.map(|(trial, _)| *trial)
    }
}

/// As the text of a pull request shows them.
impl fmt::Display for Trials<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("| Taken out | What fell |\n|---|---|\n")?;
        for (trial, tried) in &self.0 {
            let tried = match tried {
                // Another test may notice it.
                Tried::Held(_) | Tried::Unreached if !trial.untold.is_empty() => {
                    format!("not known: {}; {tried}", OwnStarts(&trial.untold))
                }
                tried => tried.to_string(),
            };
            let tried = tried.replace('|', "\\|");
            writeln!(f, "| {} | {tried} |", trial.name.replace('|', "\\|"))?;
        }
        Ok(())
    }
}

impl PickedTests {
    /// The trials that they run for.
    pub fn trials(&self) -> &[Trial] {
        &self.trials
    }

    /// Whether they run for trials.
    pub fn tries(&self) -> bool {
        !self.trials.is_empty()
    }

    /// What became of each trial by the `log` of the run; none for a run without trials. Each job of the run tells of the
    /// trials that those before it left, in their order.
    pub fn tried(&self, log: &str) -> Option<Trials<'_>> {
        if self.trials.is_empty() {
            return None;
        }
        let mut told: Vec<Tried> = self
            .trials
            .iter()
            .map(|trial| match &trial.tests {
                Some(tests) if tests.is_empty() => Tried::Unreached,
                _ => Tried::Untold,
            })
            .collect();
        let untold = |told: &[Tried]| -> Vec<usize> {
            let each = told.iter().enumerate();
            each.filter(|(_, tried)| **tried == Tried::Untold)
                .map(|(at, _)| at)
                .collect()
        };
        // Nothing is an answer before the first head: a test may print what looks like one.
        let mut job = Vec::new();
        for line in log.lines() {
            if line.starts_with(HEAD) {
                job = untold(&told);
            } else if let Some((at, tried)) = Tried::read(line)
                && let Some(at) = job.get(at)
            {
                told[*at] = tried;
            }
        }
        Some(Trials(self.trials.iter().zip(told).collect()))
    }

    /// The run of the trials that `log` has not told of yet; none where it told of each.
    pub(crate) fn untold(&self, log: &str) -> Option<PickedTests> {
        let trials: Vec<Trial> = self.tried(log)?.untold().cloned().collect();
        let mut left = (!trials.is_empty()).then(|| self.clone())?;
        left.stands = log.lines().any(|line| line.starts_with(HEAD));
        left.trials = trials;
        Some(left)
    }

    /// `tree` with what the machine needs for the trials. A trial that changes a file of `pins` stays, since that machine
    /// holds the packages of main alone.
    pub(crate) fn laid(
        &self,
        git: &Git<'_>,
        tree: &Sha,
        pins: &BTreeSet<String>,
    ) -> Result<Sha, Stays> {
        let mut texts: BTreeMap<String, String> =
            [(format!("{LAID}/tests"), self.digests())].into();
        for (at, trial) in self.trials.iter().enumerate() {
            let changed = git.changed(tree, &trial.tree)?;
            let named = |path: &str| path.rsplit('/').next().map(str::to_owned);
            if let Some(pin) = changed.iter().find(|change| {
                named(&change.path).is_some_and(|name| pins.contains(&name))
            }) {
                return Err(Stays::Amiss(format!(
                    "the trial {} changes {}, and the other machine holds the packages of main",
                    trial.name, pin.path
                )));
            }
            let place = format!("{LAID}/{}", at + 1);
            let digests = trial.tests.as_ref().map(PickedTests::digests_of);
            texts.insert(format!("{place}.tests"), digests.unwrap_or_default());
            texts.insert(format!("{place}.patch"), git.patch(tree, &trial.tree)?);
            if !trial.likely.is_empty() {
                let names: Vec<&str> = trial.likely.iter().map(String::as_str).collect();
                let these = format!("test(/(^|::)({})$/)", names.join("|"));
                texts.insert(format!("{place}.likely"), these);
            }
        }
        git.with(tree, &texts)
    }

    /// `own`, the call of nextest.sh, as the machine runs it for the trials, `depth` folders below the top.
    pub(crate) fn command(&self, own: Vec<String>, depth: usize) -> Vec<String> {
        let up: Vec<&str> = iter::once(".").chain(iter::repeat_n("..", depth)).collect();
        let first = if self.stands { "again" } else { "first" };
        let script = ["bash", "-c", SCRIPT, "trials", &up.join("/"), first];
        let script = script.map(str::to_owned).into_iter();
        let mut own = own;
        if let Some(digests) = own.get_mut(DIGESTS) {
            // They lie beside the files: a line of the call has no room for those of many trials.
            digests.clear();
        }
        script
            .chain([self.trials.len().to_string()])
            .chain(own)
            .collect()
    }
}

impl Tried {
    /// The place of a trial in its job, from 0 on, and what `line` says became of it.
    fn read(line: &str) -> Option<(usize, Tried)> {
        let (at, tried) = line.split_once(' ')?;
        let at = at.parse::<usize>().ok()?.checked_sub(1)?;
        let (word, more) = tried.split_once(' ').unwrap_or((tried, ""));
        let tried = match word {
            "fell" => Tried::Fell(more.to_owned()),
            "held" => Tried::Held(more.parse().ok()?),
            "unbuilt" => Tried::Unbuilt(more.to_owned()),
            "endless" => Tried::Endless,
            "unsure" => Tried::Unsure(more.to_owned()),
            _ => return None,
        };
        Some((at, tried))
    }
}
