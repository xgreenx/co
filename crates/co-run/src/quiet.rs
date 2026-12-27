//! Quiet runs: while a file of the owner's stands, one run goes at a time on this machine, with one job and one test
//! thread, and as far in the background as the settings put it.

use std::{
    collections::BTreeMap,
    path::PathBuf,
};

use serde::Deserialize;

/// What one job and one test thread is to cargo and to the tests it starts.
const ONE: [(&str, &str); 2] = [("CARGO_BUILD_JOBS", "1"), ("RUST_TEST_THREADS", "1")];

/// How a quiet run starts.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Quietly {
    /// The words before its command, a program that starts it in the background.
    #[serde(default)]
    before: Vec<String>,
    /// Variables it gets.
    #[serde(default)]
    env: BTreeMap<String, String>,
}

/// Whether this machine's runs go quietly, and how.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quiet {
    /// They do while it stands; never without one.
    file: Option<PathBuf>,
    how: Quietly,
}

impl Quiet {
    pub(crate) fn new(file: Option<PathBuf>, how: Quietly) -> Quiet {
        Quiet { file, how }
    }

    /// Whether the file stands now.
    pub(crate) fn holds(&self) -> bool {
        self.file.as_ref().is_some_and(|file| file.exists())
    }

    /// The words that start `command` quietly.
    pub(crate) fn words(&self, command: Vec<String>) -> Vec<String> {
        self.how.before.iter().cloned().chain(command).collect()
    }

    /// The variables of a quiet run.
    pub(crate) fn env(&self) -> impl Iterator<Item = (&str, &str)> {
        let own = self
            .how
            .env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()));
        ONE.into_iter().chain(own)
    }
}
