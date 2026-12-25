//! One PR as a single answer shows it.

use co_core::Sha;
use serde::Deserialize;

use crate::github::graphql::{ActivityRaw, Fragment, MergeStateRaw, Nodes, Oid};
use crate::github::pull_request::{Base, Look, Tips};

/// One PR of `look.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct LookRaw {
    #[serde(flatten)]
    merge: MergeStateRaw,
    #[serde(flatten)]
    activity: ActivityRaw,
    #[serde(rename = "baseRefOid")]
    base_tip: Sha,
    newest: Nodes<Newest>,
}

#[derive(Debug, Deserialize)]
struct Newest {
    commit: NewestCommit,
}

#[derive(Debug, Deserialize)]
struct NewestCommit {
    oid: Sha,
    parents: Nodes<Oid>,
}

impl Fragment for LookRaw {
    const NAME: &'static str = "Look";
    const TEXT: &'static str = concat!(
        include_str!("../../../graphql/merge_state.graphql"),
        include_str!("../../../graphql/activity.graphql"),
        include_str!("../../../graphql/look.graphql")
    );
    const BATCH: usize = 1;

    fn whole(&self) -> bool {
        self.activity.whole()
    }
}

impl Look {
    /// From one PR of the Look fragment; None for a PR with no commit.
    pub(crate) fn of(raw: LookRaw) -> Option<Look> {
        let newest = raw.newest.nodes.into_iter().next()?.commit;
        let base = Base {
            branch: raw.merge.base_ref_name.clone(),
            tip: raw.base_tip,
        };
        Some(Look {
            merge: raw.merge.into(),
            activity: raw.activity.into(),
            tips: Tips {
                base,
                head: newest.oid,
                parents: newest.parents.nodes.into_iter().map(|parent| parent.oid).collect(),
            },
        })
    }
}
