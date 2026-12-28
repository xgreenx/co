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
    iter,
};

/// The form of a record: another number is read as none. The images of other repositories write the one of the commit that
/// `recorder` in `server/guest/tools.sh` names: raise both.
pub const RECORD: u32 = 1;

/// What each test of a commit ran, in the programs that it started too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "Written", try_from = "Written")]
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
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RanFunction {
    /// Its file.
    pub file: String,
    /// The line of its signature.
    pub first: u32,
    /// Its last line.
    pub last: u32,
}

/// A record as its file holds it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    version: u32,
    commit: Sha,
    /// The first and the last line of each function, by its file: their numbers follow this order.
    functions: BTreeMap<String, Vec<(u32, u32)>>,
    /// The numbers of each test's functions, each as the step from the one before: small numbers pack well.
    tests: BTreeMap<Test, Vec<u32>>,
    skipped: BTreeSet<Test>,
}

/// A test ran a function that its record does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a test ran a function beyond the {0} of its record")]
struct Beyond(usize);

impl From<Record> for Written {
    fn from(record: Record) -> Written {
        let mut order: Vec<(u32, RanFunction)> = (0..).zip(record.functions).collect();
        order.sort_by(|(_, one), (_, other)| one.cmp(other));
        let numbers: HashMap<u32, u32> = (0..)
            .zip(&order)
            .map(|(new, (old, _))| (*old, new))
            .collect();
        let tests = record.tests.into_iter().map(|(test, ran)| {
            let ran = ran.iter().filter_map(|old| numbers.get(old).copied());
            let ran: BTreeSet<u32> = ran.collect();
            let before = iter::once(0).chain(ran.iter().copied());
            let steps = ran.iter().zip(before).map(|(own, before)| own - before);
            (test, steps.collect())
        });
        let tests = tests.collect();
        let mut functions: BTreeMap<String, Vec<(u32, u32)>> = BTreeMap::new();
        for (_, RanFunction { file, first, last }) in order {
            functions.entry(file).or_default().push((first, last));
        }
        Written {
            version: record.version,
            commit: record.commit,
            functions,
            tests,
            skipped: record.skipped,
        }
    }
}

impl TryFrom<Written> for Record {
    type Error = Beyond;

    fn try_from(written: Written) -> Result<Record, Beyond> {
        let functions = written.functions.into_iter().flat_map(|(file, places)| {
            places.into_iter().map(move |(first, last)| RanFunction {
                file: file.clone(),
                first,
                last,
            })
        });
        let functions: Vec<RanFunction> = functions.collect();
        let beyond = Beyond(functions.len());
        let tests = written.tests.into_iter().map(|(test, steps)| {
            let mut last = 0_u32;
            let ran = steps.into_iter().map(|step| {
                last = last.checked_add(step).ok_or(beyond)?;
                let is_held = functions.get(last as usize).is_some();
                is_held.then_some(last).ok_or(beyond)
            });
            Ok((test, ran.collect::<Result<_, _>>()?))
        });
        let tests = tests.collect::<Result<_, _>>()?;
        Ok(Record {
            version: written.version,
            commit: written.commit,
            functions,
            tests,
            skipped: written.skipped,
        })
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
