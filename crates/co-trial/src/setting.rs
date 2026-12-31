//! `trial.toml`: which file of a version tries a change, and by which command.

use std::fmt;

use serde::Deserialize;
use thiserror::Error;

/// The file with the setting, at the top of a project.
pub(crate) const SETTING: &str = "trial.toml";

/// What `trial.toml` says.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// The file that each version brings.
    pub brings: InProject,
    /// The words that try the change, which the files follow, the newest version's first.
    pub command: Vec<String>,
    /// What to do where a version refuses the change.
    #[serde(default)]
    pub refused: String,
}

/// The setting of another version, which may hold what this one does not know.
#[derive(Deserialize)]
pub(crate) struct Moved {
    pub(crate) brings: InProject,
}

/// The path of a file in the project.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub struct InProject(String);

/// A text that names no file in the project.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("this is no path in the project: {0:?}")]
pub struct NoPath(String);

impl TryFrom<String> for InProject {
    type Error = NoPath;

    fn try_from(path: String) -> Result<InProject, NoPath> {
        let plain = |sign: char| sign.is_ascii_alphanumeric() || "_.-".contains(sign);
        let named =
            |part: &str| !matches!(part, "" | "." | "..") && part.chars().all(plain);
        if path.split('/').all(named) {
            Ok(InProject(path))
        } else {
            Err(NoPath(path))
        }
    }
}

impl fmt::Display for InProject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
