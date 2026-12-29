//! A source of the settings: a repository that answers may draw on, at which version, and whose questions its files
//! answer.

use std::path::{
    Component,
    Path,
    PathBuf,
};

use co_core::Repo;
use serde::{
    Deserialize,
    Serialize,
};

/// A repository that an answer may draw on.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlackSource {
    /// The repository.
    pub repository: Repo,
    /// The version that is read.
    pub at: SlackRevision,
    /// Whether it is private: only then somebody signs in to fetch it.
    #[serde(default)]
    pub private: bool,
    /// What of it is open.
    pub open: Vec<SlackOpen>,
}

/// Files of a repository that are open to the questions of one level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlackOpen {
    /// The files and folders, `.` for all of it.
    pub paths: Vec<PathBuf>,
    /// Whose questions they answer.
    pub level: SlackLevel,
    /// Whether the repository's pull requests may be told of too.
    #[serde(default)]
    pub requests: bool,
}

impl SlackOpen {
    /// Whether `path` is one of its files.
    pub fn holds(&self, path: &Path) -> bool {
        inside(path)
            && self
                .paths
                .iter()
                .any(|open| path.starts_with(open.strip_prefix(".").unwrap_or(open)))
    }

    /// The first of its paths that is none in the repository.
    pub fn stray(&self) -> Option<&Path> {
        self.paths
            .iter()
            .map(PathBuf::as_path)
            .find(|path| !inside(path))
    }
}

/// Whether `path` names something in the repository, and no way out of it.
fn inside(path: &Path) -> bool {
    path.components().next().is_some()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

/// The version of a repository that is read.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackRevision {
    /// Its main branch.
    Main,
    /// What its users have now, by the workflow that brings it to them.
    Live(LiveBy),
}

/// The workflow whose runs bring a repository's code to its users: each deploys the commit that it runs on.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveBy {
    /// Its file's name.
    pub workflow: String,
    /// The event whose runs deploy, such as `workflow_dispatch`.
    pub event: String,
}

/// Whose questions a source answers, each with what stands before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackLevel {
    /// Everybody's in a channel of the company.
    Company,
    /// A direct message of somebody who gives tasks.
    Work,
}
