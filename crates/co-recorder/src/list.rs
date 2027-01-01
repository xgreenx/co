//! The tests and programs of the workspace, as nextest lists them.

use co_callers::Test;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{
        Path,
        PathBuf,
    },
};

/// What `cargo nextest list --message-format json` prints.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct List {
    rust_build_meta: Built,
    rust_suites: BTreeMap<String, Suite>,
}

/// What was built.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Built {
    /// The folder of all of it.
    target_directory: PathBuf,
    /// The programs of each package that are no tests.
    non_test_binaries: BTreeMap<String, Vec<Program>>,
}

/// A program below the folder.
#[derive(Clone, Debug, Deserialize)]
struct Program {
    path: PathBuf,
}

/// A test program.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Suite {
    binary_path: PathBuf,
    testcases: BTreeMap<String, Case>,
}

/// A test.
#[derive(Clone, Debug, Deserialize)]
struct Case {
    /// Whether it runs only when it is asked for.
    ignored: bool,
}

impl List {
    /// The tests, each with whether it runs only when it is asked for.
    pub(crate) fn tests(&self) -> impl Iterator<Item = (Test, bool)> {
        self.rust_suites.iter().flat_map(|(program, suite)| {
            suite.testcases.iter().map(|(name, case)| {
                let test = Test {
                    program: program.clone(),
                    name: name.clone(),
                };
                (test, case.ignored)
            })
        })
    }

    /// All programs, those of the tests too.
    pub(crate) fn programs(&self) -> impl Iterator<Item = PathBuf> {
        let built = &self.rust_build_meta;
        let folder: &Path = &built.target_directory;
        let others = built.non_test_binaries.values().flatten();
        let others = others.map(|program| folder.join(&program.path));
        let suites = self.rust_suites.values();
        others.chain(suites.map(|suite| suite.binary_path.clone()))
    }
}
