//! One PR as a single answer shows it.

use co_core::Sha;
use serde::Deserialize;

use crate::github::{
    graphql::{
        ActivityRaw,
        Fragment,
        MergeStateRaw,
        Newest,
        Nodes,
        merge_state::MERGE_BATCH,
    },
    pull_request::{
        Base,
        Look,
        Tips,
    },
};

/// One PR of `look.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct LookRaw {
    #[serde(flatten)]
    merge: MergeStateRaw,
    #[serde(flatten)]
    activity: ActivityRaw,
    body: String,
    #[serde(rename = "baseRefOid")]
    base_tip: Sha,
    newest: Nodes<Newest>,
}

impl Fragment for LookRaw {
    const NAME: &'static str = "Look";
    const TEXT: &'static str = concat!(
        include_str!("../../../graphql/merge_state.graphql"),
        include_str!("../../../graphql/activity.graphql"),
        include_str!("../../../graphql/look.graphql")
    );
    const BATCH: usize = MERGE_BATCH;

    fn whole(&self) -> bool {
        self.activity.whole()
    }
}

impl Look {
    /// From one PR of the Look fragment; None for a PR with no commit.
    pub(crate) fn of(raw: LookRaw) -> Option<Look> {
        let base = Base {
            branch: raw.merge.base_ref_name.clone(),
            tip: raw.base_tip,
        };
        Some(Look {
            tips: Tips::of(base, raw.newest)?,
            merge: raw.merge.into(),
            activity: raw.activity.into(),
            text: Some(raw.body),
        })
    }
}
