//! How a PR ended.

use co_core::{
    PrState,
    Sha,
};
use serde::Deserialize;

use crate::github::{
    graphql::{
        Author,
        Fragment,
        Named,
        Oid,
        STATE_BATCH,
        SizeRaw,
    },
    pull_request::{
        Association,
        Settlement,
        Title,
    },
    stamp::Stamp,
};

/// One PR of `settled.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettledRaw {
    state: PrState,
    title: String,
    author: Option<Author>,
    author_association: Association,
    merged_at: Option<Stamp>,
    merged_by: Option<Named>,
    closed_at: Option<Stamp>,
    base_ref_name: String,
    head_ref_name: Option<String>,
    is_cross_repository: bool,
    head_ref_oid: Sha,
    #[serde(flatten)]
    size: SizeRaw,
    merge_commit: Option<Oid>,
}

impl Fragment for SettledRaw {
    const NAME: &'static str = "Settled";
    const TEXT: &'static str = include_str!("../../../graphql/settled.graphql");
    const BATCH: usize = STATE_BATCH;

    fn whole(&self) -> bool {
        Author::tied(self.author.as_ref(), self.author_association)
    }
}

impl From<SettledRaw> for Settlement {
    fn from(raw: SettledRaw) -> Self {
        let merged = raw.state == PrState::Merged;
        let opener = raw.author.unwrap_or_else(Author::ghost).login;
        Self {
            state: raw.state,
            title: Title {
                text: raw.title,
                outside: !raw.author_association.inside() && !opener.looked_after(),
            },
            at: if merged { raw.merged_at } else { raw.closed_at }.map(|s| s.0),
            by: raw
                .merged_by
                .filter(|_| merged)
                .map(|a| a.login.to_string())
                .unwrap_or_default(),
            base: raw.base_ref_name,
            branch: raw.head_ref_name.unwrap_or_default(),
            fork: raw.is_cross_repository,
            head: raw.head_ref_oid,
            size: Some(raw.size.into()),
            commit: raw.merge_commit.filter(|_| merged).map(|commit| commit.oid),
        }
    }
}
