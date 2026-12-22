//! `build/reader.toml`: the model that reads a note, what one reading may cost, and the clones it opens.

use std::collections::BTreeMap;
use std::path::PathBuf;

use co_core::{Build, ConfigError, Home};
use serde::Deserialize;

/// The file's name in the build folder.
pub const FILE: &str = "reader.toml";

/// `build/reader.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReaderToml {
    /// The model, by its id in a model call.
    pub model: String,
    /// The most one reading may cost, in dollars at list price.
    pub dollars: f64,
    /// Each repository's clone under the home, by `<owner>/<name>`.
    repositories: BTreeMap<String, PathBuf>,
}

impl ReaderToml {
    /// The file in `build`.
    pub fn of(build: &Build) -> Result<ReaderToml, ConfigError> {
        toml::from_str(&build.text(FILE)?).map_err(|source| ConfigError::Toml {
            name: FILE.to_owned(),
            source: Box::new(source),
        })
    }

    /// Each repository's clone, by `<owner>/<name>`.
    pub fn clones(&self, home: &Home) -> BTreeMap<String, PathBuf> {
        self.repositories
            .iter()
            .map(|(name, clone)| (name.clone(), home.path().join(clone)))
            .collect()
    }
}
