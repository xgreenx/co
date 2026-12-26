//! The main branches whose checks are watched: the `[[main]]` rows of `runs.toml`.

use std::collections::BTreeMap;

use co_core::{Build, ConfigError, Repo};
use jiff::SignedDuration;
use serde::Deserialize;

/// The workflow runs and the main branches that are watched.
const RUNS: &str = "runs.toml";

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
    /// Whether `co pr merge` merges nothing onto the branch while it is red, but what mends it.
    #[serde(default)]
    pub stops_merges: bool,
    /// How many of its pull requests are ready or finished drafts at most, before no further one is opened.
    #[serde(default = "MainRow::most_ready")]
    pub most_ready: usize,
}

/// The file's `[[main]]` rows; its others are the run watch's.
#[derive(Default, Deserialize)]
struct MainRows {
    #[serde(default)]
    main: Vec<MainRow>,
}

impl MainRows {
    /// The rows, refused where one stops merges and names no check that could turn red.
    fn judged(self) -> Result<Vec<MainRow>, ConfigError> {
        match self
            .main
            .iter()
            .find(|row| row.stops_merges && row.workflows.is_empty())
        {
            Some(row) => Err(ConfigError::Empty {
                place: format!("{RUNS}: workflows of {}, which stops_merges needs,", row.repo),
            }),
            None => Ok(self.main),
        }
    }
}

impl MainRow {
    /// Where a row names no number, and for a repository without a row.
    pub const fn most_ready() -> usize {
        5
    }

    /// The rows of `runs.toml` in `build`; none where there is no such file.
    pub fn all(build: &Build) -> Result<Vec<MainRow>, ConfigError> {
        build.read_if_there::<MainRows>(RUNS)?.unwrap_or_default().judged()
    }

    /// The rows in `text`, a runs file's.
    pub fn read(text: &str) -> Result<Vec<MainRow>, ConfigError> {
        Build::parse::<MainRows>(RUNS, text)?.judged()
    }
}
