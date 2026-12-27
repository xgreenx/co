//! The pull requests of a repository that changed last.

use co_core::{
    PrState,
    PullRequestRef,
    Repo,
};
use serde::Deserialize;

use crate::github::{
    graphql::{
        Author,
        Nodes,
    },
    pull_request::{
        Association,
        Headline,
    },
    stamp::Stamp,
};

/// The open and merged pull requests of a repository that changed last.
pub(crate) const NEWEST: &str = include_str!("../../../graphql/newest.graphql");

/// What [`NEWEST`] reads of a repository.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewestRaw {
    pull_requests: Nodes<HeadlineRaw>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadlineRaw {
    number: u64,
    title: String,
    state: PrState,
    created_at: Stamp,
    merged_at: Option<Stamp>,
    author_association: Association,
    author: Option<Author>,
}

impl NewestRaw {
    /// The headlines of `repo`'s.
    pub(crate) fn of(self, repo: &Repo) -> Vec<Headline> {
        let headline = |raw: HeadlineRaw| Headline {
            pr: PullRequestRef {
                repo: repo.clone(),
                number: raw.number,
            },
            title: raw.title,
            state: raw.state,
            since: raw.merged_at.unwrap_or(raw.created_at).0,
            author: raw.author.unwrap_or_else(Author::ghost).login,
            association: raw.author_association,
        };
        self.pull_requests.nodes.into_iter().map(headline).collect()
    }
}
