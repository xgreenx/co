//! The merged PRs that a PR's commits belong to.

use std::collections::BTreeMap;

use co_core::{
    PullRequestRef,
    Sha,
};
use serde::Deserialize;

use crate::github::{
    graphql::{
        Fragment,
        Nodes,
        Oid,
    },
    pull_request::Merged,
};

/// The PRs each of a PR's commits belongs to.
#[derive(Debug, Deserialize)]
pub(crate) struct MergedBelowRaw {
    commits: Nodes<HeldCommit>,
}

#[derive(Debug, Deserialize)]
struct HeldCommit {
    commit: Holders,
}

#[derive(Debug, Deserialize)]
struct Holders {
    #[serde(rename = "associatedPullRequests")]
    prs: Nodes<Holder>,
}

/// One PR a commit belongs to.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Holder {
    number: u64,
    head_ref_oid: Sha,
    base_ref_name: String,
    /// None where that repository is gone.
    base_repository: Option<HolderRepo>,
    /// None for a PR not merged.
    merge_commit: Option<Oid>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HolderRepo {
    name_with_owner: String,
}

impl Fragment for MergedBelowRaw {
    const NAME: &'static str = "MergedBelow";
    const TEXT: &'static str = include_str!("../../../graphql/merged-below.graphql");
    const BATCH: usize = 1;
}

impl MergedBelowRaw {
    /// The merged PRs among them, each once, but for `pr` itself and those of another repository.
    pub(crate) fn others(self, pr: &PullRequestRef) -> Vec<Merged> {
        let holders = self
            .commits
            .nodes
            .into_iter()
            .flat_map(|held| held.commit.prs.nodes);
        let ours = holders.filter(|holder| {
            let of = holder.base_repository.as_ref();
            of.is_some_and(|of| of.name_with_owner.eq_ignore_ascii_case(pr.repo.as_str()))
        });
        let merged =
            ours.filter(|holder| holder.number != pr.number)
                .filter_map(|holder| {
                    let merged = Merged {
                        number: holder.number,
                        head: holder.head_ref_oid,
                        base: holder.base_ref_name,
                        landed: holder.merge_commit?.oid,
                    };
                    Some((merged.number, merged))
                });
        merged.collect::<BTreeMap<_, _>>().into_values().collect()
    }
}
