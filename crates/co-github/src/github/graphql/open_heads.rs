//! The heads of the open pull requests of many repositories.

use co_core::{
    PullRequestRef,
    Repo,
    Sha,
};
use serde::Deserialize;

use crate::github::{
    graphql::Nodes,
    pull_request::OpenHead,
};

/// What `open_heads.graphql` reads of a repository.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OpenHeadsRaw {
    pull_requests: Nodes<OpenHeadRaw>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenHeadRaw {
    number: u64,
    head_ref_oid: Sha,
    base_ref_name: String,
    is_draft: bool,
}

impl OpenHeadsRaw {
    pub(crate) const NAME: &'static str = "OpenHeads";
    pub(crate) const TEXT: &'static str =
        include_str!("../../../graphql/open_heads.graphql");
    /// How many repositories one query names.
    pub(crate) const BATCH: usize = 50;

    /// Those of `repo`.
    pub(crate) fn of(self, repo: &Repo) -> Vec<OpenHead> {
        let nodes = self.pull_requests.nodes.into_iter();
        let open = nodes.map(|raw| OpenHead {
            pr: PullRequestRef {
                repo: repo.clone(),
                number: raw.number,
            },
            head: raw.head_ref_oid,
            base: raw.base_ref_name,
            draft: raw.is_draft,
        });
        open.collect()
    }
}
