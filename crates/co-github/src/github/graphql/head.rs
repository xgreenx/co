//! A PR's head, its size and who is asked to review it.

use std::collections::HashMap;

use co_core::{
    At,
    PrState,
    Sha,
};
use serde::Deserialize;

use crate::github::{
    graphql::{
        Author,
        Fragment,
        Nodes,
        PR_BATCH,
    },
    login::Login,
    pull_request::{
        Asked,
        Association,
        Head,
    },
    stamp::Stamp,
};

/// One PR of `head.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HeadRaw {
    head_ref_oid: Sha,
    title: String,
    created_at: Stamp,
    additions: u64,
    deletions: u64,
    changed_files: u64,
    state: PrState,
    is_draft: bool,
    is_cross_repository: bool,
    author: Option<Author>,
    author_association: Association,
    base_ref_name: String,
    head_ref_name: String,
    timeline_items: Nodes<BaseMove>,
    readied: Nodes<Readied>,
    review_requests: Nodes<ReviewRequest>,
    requests: Nodes<RequestedAt>,
}

/// GitHub's move of a PR onto its deleted base's own base.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BaseMove {
    old_base: String,
}

/// The moment its author marked a draft ready.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Readied {
    created_at: Stamp,
}

/// A review asked of a user or a team; none where the reader may not see whom.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewRequest {
    requested_reviewer: Option<Reviewer>,
}

impl ReviewRequest {
    /// The user it asks; none for a team.
    fn user(self) -> Option<Login> {
        self.requested_reviewer?.login
    }
}

/// One time a review was asked of a user or a team, answered since or not.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestedAt {
    created_at: Stamp,
    #[serde(flatten)]
    request: ReviewRequest,
}

/// Who is asked: a user by login, a team by nothing the fragment reads.
#[derive(Debug, Deserialize)]
struct Reviewer {
    login: Option<Login>,
}

impl Fragment for HeadRaw {
    const NAME: &'static str = "Head";
    const TEXT: &'static str = include_str!("../../../graphql/head.graphql");
    const BATCH: usize = PR_BATCH;

    fn whole(&self) -> bool {
        Author::tied(self.author.as_ref(), self.author_association)
    }
}

impl From<HeadRaw> for Head {
    fn from(raw: HeadRaw) -> Self {
        // GitHub lists them oldest first, so a user's last request is the one kept.
        let requests = raw.requests.nodes.into_iter();
        let last: HashMap<Login, At> = requests
            .filter_map(|event| Some((event.request.user()?, event.created_at.0)))
            .collect();
        Self {
            sha: raw.head_ref_oid,
            title: raw.title,
            ready_since: raw
                .readied
                .nodes
                .last()
                .map_or(raw.created_at.0, |readied| readied.created_at.0),
            additions: raw.additions,
            deletions: raw.deletions,
            files: raw.changed_files,
            state: raw.state,
            draft: raw.is_draft,
            fork: raw.is_cross_repository,
            author: raw.author.map_or_else(Login::ghost, |author| author.login),
            member: raw.author_association.inside(),
            base: raw.base_ref_name,
            branch: raw.head_ref_name,
            deleted_base: raw
                .timeline_items
                .nodes
                .into_iter()
                .next_back()
                .map(|moved| moved.old_base),
            asked: raw
                .review_requests
                .nodes
                .into_iter()
                .filter_map(ReviewRequest::user)
                .map(|of| Asked {
                    at: last.get(&of).copied(),
                    of,
                })
                .collect(),
        }
    }
}
