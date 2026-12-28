//! The tests that a run of every one keeps to: those that its change can affect.

use std::{
    collections::BTreeSet,
    fmt,
    ops::Not,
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
    /// Whether the run ends at the first of them that fails.
    #[serde(default, skip_serializing_if = "Not::not")]
    first: bool,
}

impl PickedTests {
    /// Those of `names` of `all` tests; none where they are too many to be sent.
    pub fn of(names: BTreeSet<String>, all: usize) -> Option<PickedTests> {
        (names.len() <= MOST).then_some(PickedTests {
            names,
            all,
            first: false,
        })
    }

    /// The same, in a run that ends at the first of them that fails.
    pub fn until_one_fails(self) -> PickedTests {
        PickedTests {
            first: true,
            ..self
        }
    }

    /// Whether the run ends at the first of them that fails.
    pub(crate) fn ends_early(&self) -> bool {
        self.first
    }

    /// The words of `command`, but for those by which it goes on past the first that fails where it ends there.
    pub(crate) fn kept(&self, mut command: Vec<String>) -> Vec<String> {
        command.retain(|word| !self.first || word != GOES_ON);
        command
    }

    /// The digests of the names, one behind the other, as one word.
    pub(crate) fn digests(&self) -> String {
        let mut digests = Vec::with_capacity(self.names.len() * DIGEST);
        for name in &self.names {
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
        write!(f, "{} of {} tests", self.names.len(), self.all)?;
        match self.first {
            true => write!(f, ", until one fails"),
            false => Ok(()),
        }
    }
}
