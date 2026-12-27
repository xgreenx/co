//! Where a PR's two ends stand, and how many files lie between them.

use co_core::Sha;
use serde::Deserialize;

use crate::github::{
    graphql::{
        Fragment,
        STATE_BATCH,
    },
    held::Ends,
};

/// One PR of `ends.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EndsRaw {
    base_ref_oid: Sha,
    head_ref_oid: Sha,
    changed_files: u64,
}

impl Fragment for EndsRaw {
    const NAME: &'static str = "Ends";
    const TEXT: &'static str = include_str!("../../../graphql/ends.graphql");
    const BATCH: usize = STATE_BATCH;
}

impl From<EndsRaw> for Ends {
    fn from(raw: EndsRaw) -> Ends {
        Ends {
            base: raw.base_ref_oid,
            head: raw.head_ref_oid,
            files: raw.changed_files,
        }
    }
}
