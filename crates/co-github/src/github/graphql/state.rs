//! Whether a PR is open, and who opened it.

use co_core::PrState;
use serde::Deserialize;

use crate::github::graphql::{Author, Fragment, STATE_BATCH};
use crate::github::pull_request::LinkState;

/// One PR of `state.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StateRaw {
    state: PrState,
    is_draft: bool,
    author: Option<Author>,
}

impl Fragment for StateRaw {
    const NAME: &'static str = "State";
    const TEXT: &'static str = include_str!("../../../graphql/state.graphql");
    const BATCH: usize = STATE_BATCH;
}

impl From<StateRaw> for LinkState {
    /// A deleted account's PR is the ghost's.
    fn from(raw: StateRaw) -> Self {
        let author = raw.author.unwrap_or_else(Author::ghost);
        Self {
            state: raw.state,
            draft: raw.is_draft,
            bot: author.bot(),
            author: author.login,
        }
    }
}
