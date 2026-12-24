//! The main branches whose checks are watched: the `[[main]]` rows of `runs.toml`.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::SignedDuration;
use serde::Deserialize;

use super::{Build, ConfigError, RUNS};
use crate::Repo;

/// A `[[main]]` row of `build/runs.toml`: a repository whose main branch's checks are watched.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MainRow {
    /// The repository.
    pub repo: Repo,
    /// Its main branch.
    pub branch: String,
    /// The job that passes when the tests did, by its workflow file.
    pub workflows: BTreeMap<String, String>,
    /// How long a red branch waits for its repair before the team lead hears again, such as `30m`.
    pub repair: SignedDuration,
}

/// The file's `[[main]]` rows; its others are the run watch's.
#[derive(Deserialize)]
struct MainRows {
    #[serde(default)]
    main: Vec<MainRow>,
}

impl MainRow {
    /// The rows of the runs file at `path`.
    pub fn load(path: &Path) -> Result<Vec<MainRow>, ConfigError> {
        MainRow::read(&Build::on_disk(RUNS, path)?)
    }

    /// The rows in `text`, a runs file's.
    pub fn read(text: &str) -> Result<Vec<MainRow>, ConfigError> {
        Build::parse::<MainRows>(RUNS, text).map(|rows| rows.main)
    }
}
