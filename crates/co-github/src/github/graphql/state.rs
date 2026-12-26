//! Whether a PR is open.

use co_core::PrState;
use serde::Deserialize;

use crate::github::graphql::{
    Fragment,
    STATE_BATCH,
};

/// One PR of `state.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct StateRaw {
    state: PrState,
}

impl Fragment for StateRaw {
    const NAME: &'static str = "State";
    const TEXT: &'static str = include_str!("../../../graphql/state.graphql");
    const BATCH: usize = STATE_BATCH;
}

impl From<StateRaw> for PrState {
    fn from(raw: StateRaw) -> PrState {
        raw.state
    }
}
