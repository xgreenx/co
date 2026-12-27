//! Where a PR's two ends stand.

use co_core::Sha;
use serde::Deserialize;

use crate::github::{
    graphql::{
        Fragment,
        Nodes,
        Oid,
        STATE_BATCH,
    },
    pull_request::{
        Base,
        Tips,
    },
};

/// One PR of `tips.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct TipsRaw {
    #[serde(rename = "baseRefName")]
    branch: String,
    #[serde(rename = "baseRefOid")]
    tip: Sha,
    newest: Nodes<Newest>,
}

/// The last commit of a PR.
#[derive(Debug, Deserialize)]
pub(crate) struct Newest {
    commit: NewestCommit,
}

#[derive(Debug, Deserialize)]
struct NewestCommit {
    oid: Sha,
    parents: Nodes<Oid>,
}

impl Fragment for TipsRaw {
    const NAME: &'static str = "Tips";
    const TEXT: &'static str = include_str!("../../../graphql/tips.graphql");
    const BATCH: usize = STATE_BATCH;
}

impl From<TipsRaw> for Option<Tips> {
    fn from(
        TipsRaw {
            branch,
            tip,
            newest,
        }: TipsRaw,
    ) -> Self {
        Tips::of(Base { branch, tip }, newest)
    }
}

impl Tips {
    /// Of a PR onto `base` whose last commit is `newest`; None for a PR with no commit.
    pub(crate) fn of(base: Base, newest: Nodes<Newest>) -> Option<Tips> {
        let NewestCommit { oid, parents } = newest.nodes.into_iter().next()?.commit;
        Some(Tips {
            base,
            head: oid,
            parents: parents.nodes.into_iter().map(|parent| parent.oid).collect(),
        })
    }
}
