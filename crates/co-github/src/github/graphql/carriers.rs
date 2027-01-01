//! The PRs that a commit belongs to.

use co_core::{
    PullRequestRef,
    Repo,
};
use serde::Deserialize;

use crate::github::{
    graphql::{
        Author,
        Nodes,
    },
    pull_request::Carrier,
};

/// What `carriers.graphql` answers of one commit.
#[derive(Debug, Deserialize)]
pub(crate) struct CarriersRaw {
    #[serde(rename = "associatedPullRequests")]
    prs: Nodes<CarrierRaw>,
}

/// One of its PRs.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CarrierRaw {
    url: PullRequestRef,
    is_cross_repository: bool,
    /// None where the account is gone.
    author: Option<Author>,
}

impl CarriersRaw {
    /// The query's part that asks it of an object.
    pub(crate) const FIELDS: &'static str = "...Carriers";
    pub(crate) const TEXT: &'static str =
        include_str!("../../../graphql/carriers.graphql");

    /// Those of `repo`: a fork has PRs of its own, which its people alone open and merge.
    pub(crate) fn of(self, repo: &Repo) -> Vec<Carrier> {
        let of_repo = |raw: &CarrierRaw| {
            let of = raw.url.repo.as_str();
            of.eq_ignore_ascii_case(repo.as_str())
        };
        let raws = self.prs.nodes.into_iter().filter(of_repo);
        raws.map(|raw| Carrier {
            ours: !raw.is_cross_repository
                || raw.author.is_some_and(|by| by.login.opened_by_us()),
            pr: raw.url,
        })
        .collect()
    }
}
