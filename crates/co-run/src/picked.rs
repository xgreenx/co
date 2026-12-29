//! The tests that a run of every one keeps to: those that its change can affect.

use std::{
    collections::BTreeSet,
    fmt,
    ops,
};

use base64::{
    Engine as _,
    prelude::BASE64_STANDARD,
};
use co_core::Refuses;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

use crate::{
    away::Stays,
    trials::{
        Trial,
        Tries,
    },
};

/// How many bytes of a name's SHA-256 stand for it on the way to another machine. Two names with the same ones cost a test
/// more, never one less.
const DIGEST: usize = 3;
/// The most tests of which another machine is told: it reads what it is told of a run as one line of 32 kB, and each takes
/// four letters there.
const MOST: usize = 6_000;
/// The option by which a run tells every test that fails, in cargo and in nextest.
pub(crate) const GOES_ON: &str = "--no-fail-fast";

/// The names of a run's tests lie beside its file and were not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the names of its tests lie beside the run's file and were not read")]
pub struct NamesBeside;

impl Refuses for NamesBeside {}

impl From<NamesBeside> for Stays {
    fn from(unread: NamesBeside) -> Stays {
        Stays::Here(unread.to_string())
    }
}

/// Names of tests, or that they lie in the file beside the run's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Names {
    Here(BTreeSet<String>),
    Beside(Told),
}

/// What a run's file tells of names that lie beside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Told {
    count: usize,
    /// The SHA-256 of all of them.
    digest: String,
}

impl Names {
    /// As a run's file has them: the names, or none and what it tells of those beside it.
    pub(crate) fn split(self) -> (BTreeSet<String>, Option<Told>) {
        match self {
            Names::Here(names) => (names, None),
            Names::Beside(told) => (BTreeSet::new(), Some(told)),
        }
    }

    pub(crate) fn joined(names: BTreeSet<String>, beside: Option<Told>) -> Names {
        beside.map_or(Names::Here(names), Names::Beside)
    }

    pub(crate) fn here(&self) -> Result<&BTreeSet<String>, NamesBeside> {
        match self {
            Names::Here(names) => Ok(names),
            Names::Beside(_) => Err(NamesBeside),
        }
    }

    pub(crate) fn count(&self) -> usize {
        match self {
            Names::Here(names) => names.len(),
            Names::Beside(told) => told.count,
        }
    }

    /// What is told of them once they lie beside; without a name nothing does.
    pub(crate) fn apart(&self) -> Names {
        match self {
            Names::Here(names) if !names.is_empty() => {
                Names::Beside(Told::of(names.iter()))
            }
            names => names.clone(),
        }
    }

    /// They, where `beside` are the ones that were told of; those that are here stay.
    pub(crate) fn read<'n>(
        self,
        beside: impl IntoIterator<Item = &'n String>,
    ) -> Option<Names> {
        let Names::Beside(told) = self else {
            return Some(self);
        };
        let names: BTreeSet<String> = beside.into_iter().cloned().collect();
        (Told::of(names.iter()) == told).then_some(Names::Here(names))
    }
}

impl Told {
    fn of<'n>(names: impl ExactSizeIterator<Item = &'n String>) -> Told {
        let count = names.len();
        let mut digest = Sha256::new();
        for name in names {
            digest.update(name);
            digest.update("\n");
        }
        Told {
            count,
            digest: BASE64_STANDARD.encode(digest.finalize()),
        }
    }
}

/// The file beside a run's own: each name once, and for each trial the places of its tests among them; none for a trial that
/// runs every test.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct TestNames {
    names: Vec<String>,
    trials: Vec<Option<Vec<usize>>>,
}

/// They, by their names in the test programs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "PickedFile", into = "PickedFile")]
pub struct PickedTests {
    names: Names,
    /// How many there are in the repository.
    all: usize,
    /// The trials of the change that these tests run for, one after the other; none where they run for the files alone.
    pub(crate) trials: Vec<Tries>,
    /// Those that a trial starts ahead of the others, by their names without the modules around them. No test runs for them
    /// that would not run without.
    pub(crate) likely: BTreeSet<String>,
    /// Whether they passed on the change without a trial already.
    pub(crate) stands: bool,
}

/// They, as a run's file has them. A process of an earlier version reads it too, which knows no `beside`.
#[derive(Serialize, Deserialize)]
struct PickedFile {
    names: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    beside: Option<Told>,
    all: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    trials: Vec<Tries>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    likely: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    stands: bool,
}

impl From<PickedFile> for PickedTests {
    fn from(file: PickedFile) -> PickedTests {
        PickedTests {
            names: Names::joined(file.names, file.beside),
            all: file.all,
            trials: file.trials,
            likely: file.likely,
            stands: file.stands,
        }
    }
}

impl From<PickedTests> for PickedFile {
    fn from(picked: PickedTests) -> PickedFile {
        let (names, beside) = picked.names.split();
        PickedFile {
            names,
            beside,
            all: picked.all,
            trials: picked.trials,
            likely: picked.likely,
            stands: picked.stands,
        }
    }
}

impl PickedTests {
    /// Those of `names` of `all` tests; none where they are too many to be sent.
    pub fn of(names: BTreeSet<String>, all: usize) -> Option<PickedTests> {
        (names.len() <= MOST).then_some(PickedTests {
            names: Names::Here(names),
            all,
            trials: Vec::new(),
            likely: BTreeSet::new(),
            stands: false,
        })
    }

    /// Those that a test can notice of `trials`, of `all` tests; none where they are too many to be sent.
    pub fn trying(trials: Vec<Trial>, all: usize) -> Option<PickedTests> {
        let names = trials.iter().flat_map(|trial| trial.tests.iter().flatten());
        let picked = PickedTests::of(names.cloned().collect(), all)?;
        let trials = trials.into_iter().map(Tries::from).collect();
        Some(PickedTests { trials, ..picked })
    }

    /// The same, where each trial starts those of `likely` ahead of the others.
    pub fn first(self, likely: BTreeSet<String>) -> PickedTests {
        PickedTests { likely, ..self }
    }

    /// Those that a trial starts ahead of the others.
    pub fn likely(&self) -> &BTreeSet<String> {
        &self.likely
    }

    /// The names of the tests.
    pub fn names(&self) -> Result<&BTreeSet<String>, NamesBeside> {
        self.names.here()
    }

    /// The same with each name beside.
    pub(crate) fn apart(&self) -> PickedTests {
        PickedTests {
            names: self.names.apart(),
            all: self.all,
            trials: self.trials.iter().map(Tries::apart).collect(),
            likely: self.likely.clone(),
            stands: self.stands,
        }
    }

    /// The file for the names that are here; none where no name is.
    pub(crate) fn beside(&self) -> Option<TestNames> {
        let names = self.names.here().ok().filter(|names| !names.is_empty())?;
        let names: Vec<String> = names.iter().cloned().collect();
        let places = |tests: &Names| {
            let tests = tests.here().into_iter().flatten();
            // A name that is not among them is missed when they are read.
            tests
                .filter_map(|test| names.binary_search(test).ok())
                .collect()
        };
        let trials = self.trials.iter();
        let trials = trials
            .map(|trial| trial.tests.as_ref().map(places))
            .collect();
        Some(TestNames { names, trials })
    }

    /// Whether a name lies beside.
    pub(crate) fn is_apart(&self) -> bool {
        self.names.here().is_err()
    }

    /// The same with the names of `beside`; none where those are not the ones that were told of.
    pub(crate) fn read(self, beside: &TestNames) -> Option<PickedTests> {
        if self.trials.len() != beside.trials.len() {
            return None;
        }
        let trials = self.trials.into_iter().zip(&beside.trials);
        let trials = trials.map(|(trial, places)| {
            let places = places.iter().flatten();
            let own: Option<Vec<&String>> =
                places.map(|at| beside.names.get(*at)).collect();
            trial.read(own?)
        });
        Some(PickedTests {
            names: self.names.read(&beside.names)?,
            all: self.all,
            trials: trials.collect::<Option<_>>()?,
            likely: self.likely,
            stands: self.stands,
        })
    }

    /// How many tests the repository has.
    pub fn all(&self) -> usize {
        self.all
    }

    /// Whether every test runs that the command names: no list tells those of one of the trials.
    pub fn is_every(&self) -> bool {
        self.trials.iter().any(|trial| trial.tests.is_none())
    }

    /// The digests of the names, one behind the other, as one word; an empty one where every test runs.
    pub(crate) fn digests(&self) -> Result<String, NamesBeside> {
        match self.is_every() {
            true => Ok(String::new()),
            false => self.names().map(PickedTests::digests_of),
        }
    }

    pub(crate) fn digests_of(names: &BTreeSet<String>) -> String {
        let mut digests = Vec::with_capacity(names.len() * DIGEST);
        for name in names {
            digests.extend(Sha256::digest(name).into_iter().take(DIGEST));
        }
        BASE64_STANDARD.encode(digests)
    }

    /// What picks them behind the words of a `cargo test`.
    pub(crate) fn words(&self) -> Result<impl Iterator<Item = String>, NamesBeside> {
        let exact = ["--", "--exact"].map(str::to_owned);
        Ok(exact.into_iter().chain(self.names()?.iter().cloned()))
    }
}

impl fmt::Display for PickedTests {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.is_every() {
            true => f.write_str("every test that it names")?,
            false => write!(f, "{} of {} tests", self.names.count(), self.all)?,
        }
        match self.trials.len() {
            0 => Ok(()),
            1 => f.write_str(", then 1 trial"),
            trials => write!(f, ", then {trials} trials"),
        }
    }
}
