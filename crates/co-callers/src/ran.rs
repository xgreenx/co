//! What each test of a commit ran, as a counted build recorded it.

use crate::{
    links::{
        Links,
        Piece,
    },
    tests::Test,
};
use co_core::Sha;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
};

/// The form of a record: another number is read as none.
pub const RECORD: u32 = 1;

/// What each test of a commit ran, in the programs that it started too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// Its form, [`RECORD`].
    pub version: u32,
    /// The commit.
    pub commit: Sha,
    /// The functions that ran.
    pub functions: Vec<RanFunction>,
    /// Each test that ran, with its functions by their numbers in that list.
    pub tests: BTreeMap<Test, BTreeSet<u32>>,
    /// The tests that did not, as their code says.
    pub skipped: BTreeSet<Test>,
}

/// A function, or a closure in one, by its place in the commit.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(into = "(String, u32, u32)", from = "(String, u32, u32)")]
pub struct RanFunction {
    /// Its file.
    pub file: String,
    /// The line of its signature.
    pub first: u32,
    /// Its last line.
    pub last: u32,
}

impl From<RanFunction> for (String, u32, u32) {
    fn from(function: RanFunction) -> (String, u32, u32) {
        (function.file, function.first, function.last)
    }
}

impl From<(String, u32, u32)> for RanFunction {
    fn from((file, first, last): (String, u32, u32)) -> RanFunction {
        RanFunction { file, first, last }
    }
}

/// What each test ran, by the numbers of the pieces of its commit's code.
#[derive(Debug, Default)]
pub(crate) struct Ran<'r> {
    /// The functions of each test.
    tests: BTreeMap<&'r Test, HashSet<u32>>,
    /// The functions of all tests.
    all: HashSet<u32>,
}

impl Record {
    pub(crate) fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    /// The record that `bytes` hold; none where it has another form.
    pub fn read(bytes: &[u8]) -> serde_json::Result<Option<Record>> {
        #[derive(Deserialize)]
        struct Form {
            version: u32,
        }
        let form: Form = serde_json::from_slice(bytes)?;
        match form.version {
            RECORD => serde_json::from_slice(bytes).map(Some),
            _ => Ok(None),
        }
    }

    /// What it says of `links`, the code of its commit.
    pub(crate) fn among(&self, links: &Links) -> Ran<'_> {
        let mut functions: HashMap<&str, Vec<(u32, &Piece)>> = HashMap::new();
        for (number, piece) in links.numbered().filter(|(_, one)| one.is_function()) {
            let own = functions.entry(piece.file.as_str()).or_default();
            own.push((number, piece));
        }
        let pieces: Vec<Option<u32>> = self
            .functions
            .iter()
            .map(|ran| {
                // A closure is its function's, and a function in another one stands by itself.
                let around = functions.get(ran.file.as_str())?.iter();
                let around = around
                    .filter(|(_, one)| one.first <= ran.first && ran.last <= one.last);
                let innermost =
                    around.max_by_key(|(_, one)| (one.first, Reverse(one.last)));
                innermost.map(|(number, _)| *number)
            })
            .collect();
        let tests: BTreeMap<&Test, HashSet<u32>> = self
            .tests
            .iter()
            .map(|(test, ran)| {
                let own = ran.iter().filter_map(|one| *pieces.get(*one as usize)?);
                (test, own.collect())
            })
            .collect();
        let all = tests.values().flatten().copied().collect();
        Ran { tests, all }
    }
}

impl Ran<'_> {
    /// The functions that `test` ran; none where no record names it.
    pub(crate) fn by(&self, test: &Test) -> Option<&HashSet<u32>> {
        self.tests.get(test)
    }

    /// Whether some test ran the function `number`, so that one whose record lacks it did not.
    pub(crate) fn knows(&self, number: u32) -> bool {
        self.all.contains(&number)
    }
}
