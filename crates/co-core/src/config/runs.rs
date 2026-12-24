//! The main branches whose checks are watched: the `[[main]]` rows of `runs.toml`.

use std::collections::BTreeMap;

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
#[derive(Default, Deserialize)]
struct MainRows {
    #[serde(default)]
    main: Vec<MainRow>,
}

impl MainRow {
    /// The rows of `runs.toml` in `build`; none where there is no such file.
    pub fn all(build: &Build) -> Result<Vec<MainRow>, ConfigError> {
        let rows: MainRows = build.read_if_there(RUNS)?.unwrap_or_default();
        Ok(rows.main)
    }

    /// The rows in `text`, a runs file's.
    pub fn read(text: &str) -> Result<Vec<MainRow>, ConfigError> {
        Build::parse::<MainRows>(RUNS, text).map(|rows| rows.main)
    }

    /// The jobs that `rows` name for `branch` of `repo`.
    pub fn jobs(rows: &[MainRow], repo: &Repo, branch: &str) -> Vec<String> {
        let rows = rows.iter().filter(|row| row.repo == *repo && row.branch == branch);
        rows.flat_map(|row| row.workflows.values().cloned()).collect()
    }
}
