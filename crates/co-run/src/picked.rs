//! The tests that a run of every one keeps to: those that its change can affect.

use std::{
    collections::BTreeSet,
    fmt,
    io::{
        self,
        Write as _,
    },
};

use base64::{
    Engine as _,
    prelude::BASE64_STANDARD,
};
use flate2::{
    Compression,
    write::GzEncoder,
};
use serde::{
    Deserialize,
    Serialize,
};

/// The most bytes that their names may take on the way to another machine: it reads what it is told of a run as one line of
/// 32 kB.
const MOST: usize = 24_000;

/// They, by their names in the test programs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickedTests {
    names: BTreeSet<String>,
    /// How many there are in the repository.
    all: usize,
}

impl PickedTests {
    /// Those of `names` of `all` tests; none where they are too many to be sent.
    pub fn of(names: BTreeSet<String>, all: usize) -> io::Result<Option<PickedTests>> {
        let picked = PickedTests { names, all };
        Ok((picked.packed()?.len() <= MOST).then_some(picked))
    }

    /// The names, a line each, packed as one word.
    pub(crate) fn packed(&self) -> io::Result<String> {
        let mut packed = GzEncoder::new(Vec::new(), Compression::best());
        for name in &self.names {
            writeln!(packed, "{name}")?;
        }
        Ok(BASE64_STANDARD.encode(packed.finish()?))
    }

    /// What picks them behind the words of a `cargo test`.
    pub(crate) fn words(&self) -> impl Iterator<Item = String> {
        let exact = ["--", "--exact"].map(str::to_owned);
        exact.into_iter().chain(self.names.iter().cloned())
    }
}

impl fmt::Display for PickedTests {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {} tests", self.names.len(), self.all)
    }
}
