//! The repositories of an account.

use co_core::Repo;
use serde::Deserialize;

use crate::github::graphql::Nodes;

/// The repositories of an account.
pub(crate) const REPOSITORIES: &str =
    include_str!("../../../graphql/repositories.graphql");

/// What [`REPOSITORIES`] reads; none where GitHub knows no such account.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OwnerRaw {
    repository_owner: Option<OwnedRaw>,
}

#[derive(Debug, Deserialize)]
struct OwnedRaw {
    repositories: Nodes<NameRaw>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NameRaw {
    name_with_owner: Repo,
}

impl OwnerRaw {
    /// The repositories; none where there is no such account.
    pub(crate) fn repos(self) -> Option<Vec<Repo>> {
        let nodes = self.repository_owner?.repositories.nodes;
        Some(nodes.into_iter().map(|node| node.name_with_owner).collect())
    }
}
