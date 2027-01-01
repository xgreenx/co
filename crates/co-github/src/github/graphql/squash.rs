//! The text of a squash.

use serde::Deserialize;

pub(crate) const SQUASH: &str = include_str!("../../../graphql/squash.graphql");

/// One pull request's squash.
#[derive(Debug, Deserialize)]
pub(crate) struct SquashAt {
    pub(crate) node: Squashed,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Squashed {
    /// The branch it goes into.
    #[serde(rename = "baseRefName")]
    pub(crate) into: String,
    /// All below its title.
    #[serde(rename = "viewerMergeBodyText")]
    pub(crate) body: String,
}
