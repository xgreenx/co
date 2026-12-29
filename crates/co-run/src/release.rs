//! The release of a program that a repository names.

use std::fmt;

use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

/// The release of a program: three numbers, such as `1.8.5`, so it is one part of a path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProgramRelease(String);

/// A text that is no release.
#[derive(Debug, Error)]
#[error("`{0}` is no release of a program: three numbers, such as `1.8.5`")]
pub struct NoProgramRelease(String);

impl ProgramRelease {
    /// The one that stands right behind the first `name` of `text`.
    pub fn behind(name: &str, text: &str) -> Option<ProgramRelease> {
        text.split_once(name)
            .and_then(|(_, behind)| ProgramRelease::leading(behind))
    }

    /// The one that `text` begins with, with or without a `v`; none where it goes on to a version before a release.
    pub fn leading(text: &str) -> Option<ProgramRelease> {
        let text = text.strip_prefix('v').unwrap_or(text);
        let is_its = |letter: char| letter.is_ascii_digit() || letter == '.';
        let (release, rest) =
            text.split_at(text.find(|letter| !is_its(letter)).unwrap_or(text.len()));
        let parts: Vec<&str> = release.split('.').collect();
        (parts.len() == 3
            && parts.iter().all(|part| !part.is_empty())
            && !rest.starts_with('-'))
        .then(|| ProgramRelease(release.to_owned()))
    }
}

impl TryFrom<String> for ProgramRelease {
    type Error = NoProgramRelease;

    fn try_from(text: String) -> Result<ProgramRelease, NoProgramRelease> {
        ProgramRelease::leading(&text)
            .filter(|release| release.0 == text)
            .ok_or(NoProgramRelease(text))
    }
}

impl From<ProgramRelease> for String {
    fn from(release: ProgramRelease) -> String {
        release.0
    }
}

impl fmt::Display for ProgramRelease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
