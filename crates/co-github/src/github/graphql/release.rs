//! The release of a tag.

use serde::Deserialize;

pub(crate) const RELEASE: &str = include_str!("../../../graphql/release.graphql");

/// The release of a tag, null where there is none.
#[derive(Debug, Deserialize)]
pub(crate) struct ReleaseAt {
    pub(crate) release: Option<ReleaseRaw>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleaseRaw {
    pub(crate) is_draft: bool,
}
