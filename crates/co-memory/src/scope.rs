//! How far a memory holds: one task, one repository, one project, or the whole company.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// How far a fact holds, as its `scope.level` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FactLevel {
    /// One task.
    Task,
    /// One repository.
    Repo,
    /// One project, across its repositories.
    Project,
    /// Every task, repository and project.
    Company,
}

/// Each level by the word that names it.
const LEVELS: [(FactLevel, &str); 4] = [
    (FactLevel::Task, "task"),
    (FactLevel::Repo, "repo"),
    (FactLevel::Project, "project"),
    (FactLevel::Company, "company"),
];

/// A word that names no level.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no level: task, repo, project or company")]
pub struct FactLevelError(String);

impl FromStr for FactLevel {
    type Err = FactLevelError;

    fn from_str(word: &str) -> Result<FactLevel, FactLevelError> {
        LEVELS
            .iter()
            .find(|(_, name)| *name == word)
            .map(|(level, _)| *level)
            .ok_or_else(|| FactLevelError(word.to_owned()))
    }
}

impl fmt::Display for FactLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = LEVELS
            .iter()
            .find(|(level, _)| level == self)
            .map_or("", |(_, name)| name);
        f.write_str(name)
    }
}
