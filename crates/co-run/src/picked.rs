//! The tests that a run of every one keeps to: those that its change can affect.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    str::FromStr,
};

use base64::{
    DecodeError,
    Engine as _,
    prelude::BASE64_STANDARD,
};
use co_core::Refuses;
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};
use sha2::{
    Digest as _,
    Sha256,
};

use crate::away::Stays;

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

/// The file beside a run's own, with each name.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct TestNames {
    names: BTreeSet<String>,
}

/// They, by their names in the test programs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "PickedFile", into = "PickedFile")]
pub struct PickedTests {
    names: Names,
    /// How many there are in the repository.
    all: usize,
}

/// They, as a run's file has them. A process of an earlier version reads it too, which knows no `beside`.
#[derive(Serialize, Deserialize)]
struct PickedFile {
    names: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    beside: Option<Told>,
    all: usize,
}

impl From<PickedFile> for PickedTests {
    fn from(file: PickedFile) -> PickedTests {
        PickedTests {
            names: Names::joined(file.names, file.beside),
            all: file.all,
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
        }
    }
}

impl PickedTests {
    /// Those of `names` of `all` tests; none where they are too many to be sent.
    pub fn of(names: BTreeSet<String>, all: usize) -> Option<PickedTests> {
        (names.len() <= MOST).then_some(PickedTests {
            names: Names::Here(names),
            all,
        })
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
        }
    }

    /// The file for the names that are here; none where no name is.
    pub(crate) fn beside(&self) -> Option<TestNames> {
        let names = self.names.here().ok().filter(|names| !names.is_empty())?;
        Some(TestNames {
            names: names.clone(),
        })
    }

    /// Whether a name lies beside.
    pub(crate) fn is_apart(&self) -> bool {
        self.names.here().is_err()
    }

    /// The same with the names of `beside`; none where those are not the ones that were told of.
    pub(crate) fn read(self, beside: &TestNames) -> Option<PickedTests> {
        Some(PickedTests {
            names: self.names.read(&beside.names)?,
            all: self.all,
        })
    }

    /// How many tests the repository has.
    pub fn all(&self) -> usize {
        self.all
    }

    /// The digests of the names, one behind the other, as one word.
    pub(crate) fn digests(&self) -> Result<String, NamesBeside> {
        self.names().map(PickedTests::digests_of)
    }

    pub(crate) fn digests_of(names: &BTreeSet<String>) -> String {
        let digests: Vec<_> = names.iter().map(|name| Digests::of(name)).collect();
        BASE64_STANDARD.encode(digests.concat())
    }

    /// What picks them behind the words of a `cargo test`.
    pub(crate) fn words(&self) -> Result<impl Iterator<Item = String>, NamesBeside> {
        let exact = ["--", "--exact"].map(str::to_owned);
        Ok(exact.into_iter().chain(self.names()?.iter().cloned()))
    }
}

impl fmt::Display for PickedTests {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {} tests", self.names.count(), self.all)
    }
}

/// The digests of the tests that a run keeps to, as they reach the machine that built them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Digests(BTreeSet<[u8; DIGEST]>);

/// A word that holds no digests.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoDigests {
    /// It is no base64.
    #[error("the digests of the tests do not read: {0}")]
    Encoding(#[from] DecodeError),
    /// Its last digest is cut off.
    #[error("the last digest of the tests is cut off")]
    Cut,
}

impl FromStr for Digests {
    type Err = NoDigests;

    fn from_str(word: &str) -> Result<Digests, NoDigests> {
        let bytes = BASE64_STANDARD.decode(word)?;
        match bytes.as_chunks() {
            (digests, []) => Ok(Digests(digests.iter().copied().collect())),
            _ => Err(NoDigests::Cut),
        }
    }
}

impl Digests {
    fn of(name: &str) -> [u8; DIGEST] {
        let whole: [u8; 32] = Sha256::digest(name).into();
        let [a, b, c, ..] = whole;
        [a, b, c]
    }

    /// Those of the tests `built` that they stand for.
    pub fn among(&self, built: BTreeSet<String>) -> BuiltTests {
        let mut lacking = self.0.clone();
        let names = built.into_iter().filter(|name| {
            let digest = Digests::of(name);
            lacking.remove(&digest);
            self.0.contains(&digest)
        });
        BuiltTests {
            names: names.collect(),
            lacking: lacking.len(),
            asked: self.0.len(),
        }
    }
}

/// The tests that a run keeps to, as the machine built them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltTests {
    /// Their names.
    pub names: BTreeSet<String>,
    lacking: usize,
    asked: usize,
}

impl BuiltTests {
    /// That some of those asked for are not built there; none where each is.
    pub fn lacks(&self) -> Option<String> {
        (self.lacking > 0).then(|| {
            format!(
                "{} of the {} tests that this run keeps to are not built here by that name and do not run: code for another \
                 system, or a test that a macro names",
                self.lacking, self.asked
            )
        })
    }
}

/// The program that lists the built tests, in a form of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lister {
    /// `cargo test -- --list`.
    Cargo,
    /// `cargo nextest list --message-format json`.
    Nextest,
}

/// No program that lists tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("tests are listed by `cargo` or by `nextest`")]
pub struct NoLister;

impl FromStr for Lister {
    type Err = NoLister;

    fn from_str(name: &str) -> Result<Lister, NoLister> {
        match name {
            "cargo" => Ok(Lister::Cargo),
            "nextest" => Ok(Lister::Nextest),
            _ => Err(NoLister),
        }
    }
}

/// What nextest tells of the tests, as far as it is read.
#[derive(Deserialize)]
struct NextestList {
    #[serde(rename = "rust-suites")]
    suites: BTreeMap<String, NextestSuite>,
}

#[derive(Deserialize)]
struct NextestSuite {
    testcases: BTreeMap<String, IgnoredAny>,
}

impl Lister {
    /// The names of the tests in `list`.
    pub fn names(self, list: &str) -> Result<BTreeSet<String>, serde_json::Error> {
        match self {
            Lister::Cargo => {
                let named = list.lines().filter_map(|line| line.strip_suffix(": test"));
                Ok(named.map(str::to_owned).collect())
            }
            Lister::Nextest => {
                let list: NextestList = serde_json::from_str(list)?;
                let suites = list.suites.into_values();
                Ok(suites
                    .flat_map(|suite| suite.testcases.into_keys())
                    .collect())
            }
        }
    }
}
