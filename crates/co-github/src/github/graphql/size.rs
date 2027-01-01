//! How much a PR changes, in each fragment that reads it.

use serde::Deserialize;

use crate::github::pull_request::Size;

/// GitHub's own count of what a PR changes against its base.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SizeRaw {
    changed_files: u64,
    additions: u64,
    deletions: u64,
}

impl From<SizeRaw> for Size {
    fn from(raw: SizeRaw) -> Self {
        Size {
            files: raw.changed_files,
            added: raw.additions,
            removed: raw.deletions,
        }
    }
}
