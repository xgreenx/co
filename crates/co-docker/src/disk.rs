//! Docker's own disk. What is deleted in it stays taken from the machine until Docker gives the space back.

use std::time::Duration;

use co_core::RunError;
use serde::{Deserialize, Serialize};

use crate::containers::Docker;

/// How long the giving back may take where nothing waits on it.
pub const UNHURRIED: Duration = Duration::from_secs(600);

/// The image `fstrim` runs from.
pub const TRIMMER: &str = "rust@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578";

/// `fstrim` over Docker's folder: it tells the disk below which blocks are free, and changes no file. Only an image that
/// is here already runs, without a network, over a folder it cannot write to, with the one right the call needs.
const TRIM: [&str; 17] = [
    "run",
    "--rm",
    "--pull=never",
    "--network=none",
    "--read-only",
    "--user",
    "0",
    "--cap-drop=ALL",
    "--cap-add=SYS_ADMIN",
    "--security-opt=no-new-privileges",
    "--mount",
    "type=bind,source=/var/lib/docker,target=/disk,readonly",
    "--entrypoint",
    "/usr/sbin/fstrim",
    TRIMMER,
    "--verbose",
    "/disk",
];

/// What came back from Docker to the machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GaveBack {
    /// So many bytes.
    Bytes(u64),
    /// Nothing, and why.
    Nothing(String),
}

/// Why Docker gave nothing back.
#[derive(Debug, thiserror::Error)]
pub enum TrimError {
    /// The call failed.
    #[error(transparent)]
    Run(#[from] RunError),
    /// It ended without the number of bytes.
    #[error("fstrim named no bytes: {0:?}")]
    Unread(String),
}

impl Docker<'_> {
    /// Gives the machine the space that Docker no longer uses, given up on after `within`, and answers how many bytes
    /// that was.
    pub fn give_back(&self, within: Duration) -> Result<u64, TrimError> {
        let printed = self.call(TRIM.map(str::to_owned), within)?.stdout;
        let printed = String::from_utf8_lossy(&printed);
        // `/disk: 46.9 GiB (50320146432 bytes) trimmed`
        let bytes = printed.split_once('(').and_then(|(_, rest)| rest.split_once(" bytes)"));
        bytes
            .and_then(|(bytes, _)| bytes.parse().ok())
            .ok_or_else(|| TrimError::Unread(printed.trim().to_owned()))
    }
}

impl From<Result<u64, TrimError>> for GaveBack {
    fn from(given: Result<u64, TrimError>) -> GaveBack {
        given.map_or_else(|error| GaveBack::Nothing(error.to_string()), GaveBack::Bytes)
    }
}
