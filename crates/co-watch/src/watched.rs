//! What `runs.toml` has watched, and how its logs are read.

use std::collections::BTreeSet;

use co_core::Repo;
use co_github::MainRow;
use co_run::Runners;

use crate::runwatch::Watched;

/// The rows of `runs.toml`, as they stood together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchedRows {
    /// The workflows whose runs are read.
    pub runs: Vec<Watched>,
    /// The main branches whose checks are watched.
    pub mains: Vec<MainRow>,
    /// The workflows, by repository and file name, whose runs a manager's order stops.
    pub stops: BTreeSet<(Repo, String)>,
    /// The runners of tests, by `tests.toml`, which name the failed ones in a job's log.
    pub runners: Runners,
}

impl WatchedRows {
    /// The file's name.
    pub const FILE: &str = "runs.toml";
}
