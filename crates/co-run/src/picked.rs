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
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

use crate::trials::Trial;

/// How many bytes of a name's SHA-256 stand for it on the way to another machine. Two names with the same ones cost a test
/// more, never one less.
const DIGEST: usize = 3;
/// The most tests of which another machine is told: it reads what it is told of a run as one line of 32 kB, and each takes
/// four letters there.
const MOST: usize = 6_000;
/// The option by which a run tells every test that fails, in cargo and in nextest.
pub(crate) const GOES_ON: &str = "--no-fail-fast";

/// They, by their names in the test programs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickedTests {
    names: BTreeSet<String>,
    /// How many there are in the repository.
    all: usize,
    /// The trials of the change that these tests run for, one after the other; none where they run for the files alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) trials: Vec<Trial>,
    /// Those that a trial starts ahead of the others, by their names without the modules around them. No test runs for them
    /// that would not run without.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) likely: BTreeSet<String>,
    /// Whether they passed on the change without a trial already.
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    pub(crate) stands: bool,
}

impl PickedTests {
    /// Those of `names` of `all` tests; none where they are too many to be sent.
    pub fn of(names: BTreeSet<String>, all: usize) -> Option<PickedTests> {
        (names.len() <= MOST).then_some(PickedTests {
            names,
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
    pub fn names(&self) -> &BTreeSet<String> {
        &self.names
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
    pub(crate) fn digests(&self) -> String {
        match self.is_every() {
            true => String::new(),
            false => PickedTests::digests_of(&self.names),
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
    pub(crate) fn words(&self) -> impl Iterator<Item = String> {
        let exact = ["--", "--exact"].map(str::to_owned);
        exact.into_iter().chain(self.names.iter().cloned())
    }
}

impl fmt::Display for PickedTests {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.is_every() {
            true => f.write_str("every test that it names")?,
            false => write!(f, "{} of {} tests", self.names.len(), self.all)?,
        }
        match self.trials.len() {
            0 => Ok(()),
            1 => f.write_str(", then 1 trial"),
            trials => write!(f, ", then {trials} trials"),
        }
    }
}
