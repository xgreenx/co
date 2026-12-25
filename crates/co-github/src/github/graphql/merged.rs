//! The pull requests that brought a branch's newest commits.

use co_core::Sha;
use serde::Deserialize;

use crate::github::graphql::Nodes;

/// The newest commits of a branch at one of them.
pub(crate) const MERGED: &str = include_str!("../../../graphql/merged.graphql");

/// A commit's history, null for a commit GitHub cannot resolve.
#[derive(Debug, Deserialize)]
pub(crate) struct HistoryAt {
    pub(crate) object: Option<History>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct History {
    pub(crate) history: Nodes<Brought>,
}

/// A commit and the pull request that brought it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Brought {
    pub(crate) oid: Sha,
    pub(crate) associated_pull_requests: Nodes<Numbered>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Numbered {
    pub(crate) number: u64,
}
