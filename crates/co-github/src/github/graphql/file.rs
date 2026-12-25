//! A file at a commit.

use serde::Deserialize;

use crate::github::graphql::Oid;

/// A file at a commit, and the commit.
pub(crate) const FILE: &str = include_str!("../../../graphql/file.graphql");

/// A commit, null for a ref GitHub cannot resolve, and what stands at a path of it, null where nothing does. Its
/// text is null for a folder and for a binary or too large file.
#[derive(Debug, Deserialize)]
pub(crate) struct FileAt {
    pub(crate) commit: Option<Oid>,
    pub(crate) file: Option<BlobText>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BlobText {
    #[serde(default)]
    pub(crate) text: Option<String>,
}
