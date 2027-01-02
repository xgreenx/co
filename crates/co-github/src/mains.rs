//! The main branches whose checks are watched: the `[[main]]` rows of `runs.toml`.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Build,
    ConfigError,
    Repo,
};
use jiff::SignedDuration;
use serde::Deserialize;

use crate::{
    Ended,
    Gate,
    GitHub,
    GitHubError,
};

/// The workflow runs and the main branches that are watched.
const RUNS: &str = "runs.toml";

/// A `[[main]]` row of `build/runs.toml`: a repository whose main branch's checks are watched.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MainRow {
    /// The repository.
    pub repo: Repo,
    /// What rows of an older form name. It decides nothing: GitHub names the default branch.
    #[serde(default)]
    branch: Option<String>,
    /// The job that passes when the tests did, by its workflow file.
    pub workflows: BTreeMap<String, String>,
    /// The checks that a request into the default branch must pass, in place of those that its rules at GitHub require; those of
    /// GitHub where none is named.
    #[serde(default)]
    pub required: Vec<String>,
    /// How long a red branch waits for its repair before the team lead hears again, such as `30m`.
    pub repair: SignedDuration,
    /// The way back where a commit of the branch serves before its checks have ended: who brought a failure reads it.
    #[serde(default)]
    pub back: Option<String>,
    /// Whether `co pr merge` merges nothing onto the branch while it is red, but what mends it. Nothing merges there by itself
    /// then, a mend neither.
    #[serde(default)]
    pub stops_merges: bool,
    /// How many of its pull requests are ready at most, before no further one is opened.
    #[serde(default = "MainRow::most_ready")]
    pub most_ready: usize,
    /// How many of its drafts are open at most beside those, before a further change goes into one of them.
    #[serde(default = "MainRow::most_drafts")]
    pub most_drafts: usize,
    /// Whether a change goes into an open request of the same files or the same feature below those numbers too.
    #[serde(default)]
    pub same_files: bool,
    /// How many points the rows of one request have together at most, where several finished changes go into it.
    #[serde(default = "MainRow::most_points")]
    pub most_points: u32,
    /// How many finished changes go into one request at most, where they serve no feature in common.
    #[serde(default = "MainRow::most_joined")]
    pub most_joined: usize,
    /// How many lines a change has at most to go in with others, where its rows have no points: with points these count.
    #[serde(default = "MainRow::most_lines")]
    pub most_lines: u64,
    /// Whether a member hears ahead of a conflict: the author of a request that it conflicts with a ready one, and whoever takes
    /// a row which ready one to begin on top of. One that another stands on merges by a merge commit where it may.
    #[serde(default)]
    pub conflicts_ahead: bool,
}

/// The file's `[[main]]` rows; its others are the run watch's.
#[derive(Default, Deserialize)]
struct MainRows {
    #[serde(default)]
    main: Vec<MainRow>,
}

impl MainRow {
    /// `rows`, refused where two are of one repository, and where one stops merges and names no check that could turn red.
    pub fn judged(rows: Vec<MainRow>) -> Result<Vec<MainRow>, ConfigError> {
        let mut named = BTreeSet::new();
        if let Some(row) = rows.iter().find(|row| !named.insert(&row.repo)) {
            return Err(ConfigError::Twice {
                place: format!("{RUNS}: [[main]]"),
                named: row.repo.to_string(),
                why: "each row stands for the default branch, whatever `branch` it says, so one holds all of it",
            });
        }
        match rows
            .iter()
            .find(|row| row.stops_merges && row.workflows.is_empty())
        {
            Some(row) => Err(ConfigError::Empty {
                place: format!(
                    "{RUNS}: workflows of {}, which stops_merges needs,",
                    row.repo
                ),
            }),
            None => Ok(rows),
        }
    }

    /// The link of the red run that stops the merges onto the branch, but for its mend; none where it stops none.
    pub fn stopped_by(
        &self,
        github: &impl GitHub,
    ) -> Result<Option<String>, GitHubError> {
        if !self.stops_merges {
            return Ok(None);
        }
        let branch = github.repo_default_branch(&self.repo)?;
        for (workflow, gate) in &self.workflows {
            let runs = github.main_runs(&self.repo, workflow, &branch)?;
            let jobs = |run| github.job_attempts(&self.repo, run);
            let red = |ended: Ended| ended.red(|_| false);
            if let Some((run, Some(_))) = Gate(gate).newest(runs, jobs, red)? {
                return Ok(Some(run.url));
            }
        }
        Ok(None)
    }

    /// Where a row names no number, and for a repository without a row.
    pub const fn most_ready() -> usize {
        5
    }

    /// Where a row names no number of drafts, and for a repository without a row.
    pub const fn most_drafts() -> usize {
        3
    }

    /// Where a row names no number of points, and for a repository without a row.
    pub const fn most_points() -> u32 {
        8
    }

    /// Where a row names no number of changes, and for a repository without a row: with more of them, a finding on one holds
    /// too many others.
    pub const fn most_joined() -> usize {
        3
    }

    /// Where a row names no number of lines, and for a repository without a row.
    pub const fn most_lines() -> u64 {
        1500
    }

    /// The rows of `runs.toml` in `build`; none where there is no such file.
    pub fn all(build: &Build) -> Result<Vec<MainRow>, ConfigError> {
        let file: MainRows = build.read_if_there(RUNS)?.unwrap_or_default();
        MainRow::judged(file.main)
    }

    /// The repositories whose members hear ahead of a conflict, by the rows in `build`.
    pub fn told_ahead(build: &Build) -> Result<BTreeSet<Repo>, ConfigError> {
        let rows = MainRow::all(build)?.into_iter();
        Ok(rows
            .filter(|row| row.conflicts_ahead)
            .map(|row| row.repo)
            .collect())
    }

    /// The rows in `text`, a runs file's.
    pub fn read(text: &str) -> Result<Vec<MainRow>, ConfigError> {
        MainRow::judged(Build::parse::<MainRows>(RUNS, text)?.main)
    }
}
