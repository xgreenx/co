//! The text of a squash.

use serde::Deserialize;

pub(crate) const SQUASH: &str = include_str!("../../../graphql/squash.graphql");

/// The text of one pull request's squash.
#[derive(Debug, Deserialize)]
pub(crate) struct SquashAt {
    pub(crate) node: Squashed,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Squashed {
    /// All below its title.
    #[serde(rename = "viewerMergeBodyText")]
    pub(crate) body: String,
}
