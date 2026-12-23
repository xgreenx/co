//! Who a fact is for, the roles its `scope.role` names, and its level: how far it holds, one task, one repository, one
//! project, or the whole company.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A role a fact can be kept for: a role of `build/roles.toml`, or `operator`, who runs the memory pipeline.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FactRole(String);

impl From<&str> for FactRole {
    fn from(role: &str) -> FactRole {
        FactRole(role.to_owned())
    }
}

/// A fact's `scope`: the roles it is kept for, none meaning every role.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactScope {
    /// The roles.
    #[serde(default)]
    pub role: Vec<FactRole>,
}

impl FactScope {
    /// Whether it names no role.
    pub fn is_everyone(&self) -> bool {
        self.role.is_empty()
    }
}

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
