//! What each test of a commit ran, as a counted build recorded it.

use crate::tests::Test;
use co_core::Sha;
use serde::{
    Deserialize,
    Serialize,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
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
