//! A PR's base branch.

use co_core::Sha;
use serde::Deserialize;

use crate::github::graphql::{Fragment, STATE_BATCH};
use crate::github::pull_request::Base;

/// One PR of `base.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct BaseRaw {
    #[serde(rename = "baseRefName")]
    branch: String,
    #[serde(rename = "baseRefOid")]
    tip: Sha,
}

impl Fragment for BaseRaw {
    const NAME: &'static str = "Base";
    const TEXT: &'static str = include_str!("../../../graphql/base.graphql");
    const BATCH: usize = STATE_BATCH;
}

impl From<BaseRaw> for Base {
    fn from(BaseRaw { branch, tip }: BaseRaw) -> Self {
        Self { branch, tip }
    }
}
