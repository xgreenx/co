//! approvals.toml's `[[gate.merge.pins]]`: a line of a file that names a commit of another repository.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

use crate::config::Group;
use crate::subject::Repo;

/// A file whose line `key = "<commit>"` may move to another commit on fewer reviews than the file's other lines take.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedLine {
    /// The repository that holds the file.
    pub repo: Repo,
    /// The file.
    pub path: String,
    /// The line's key.
    pub key: String,
    /// The repository whose commit the line names.
    pub of: Repo,
    /// The review groups a move of the line needs, in place of all others: one at least, each with a role.
    #[serde(deserialize_with = "asked")]
    pub requires: Vec<Group>,
}

fn asked<'de, D: Deserializer<'de>>(groups: D) -> Result<Vec<Group>, D::Error> {
    let groups = Vec::<Group>::deserialize(groups)?;
    match groups.is_empty() || groups.iter().any(Vec::is_empty) {
        true => Err(D::Error::custom("a pinned line names no review, or one without a role")),
        false => Ok(groups),
    }
}
