//! Which news of the team was told last, over a restart.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::team::NewsId;

/// The file with the number of the newest news that was told, in the application's folder.
pub const NEWS: &str = "news";

/// That file. Without it all news the team keeps comes again, and what stands in its thread is found there.
pub(crate) struct Newest(PathBuf);

impl Newest {
    pub(crate) fn of(folder: &Path) -> Newest {
        Newest(folder.join(NEWS))
    }

    /// The newest news that was told; none where the file is missing or does not read.
    pub(crate) fn read(&self) -> Option<NewsId> {
        match fs::read(&self.0) {
            Ok(text) => serde_json::from_slice(&text)
                .inspect_err(|error| tracing::warn!(%error, "slack: the newest news does not read"))
                .ok(),
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    tracing::warn!(%error, "slack: the newest news does not read");
                }
                None
            }
        }
    }

    /// Writes down that `news` was told.
    pub(crate) fn write(&self, news: NewsId) -> io::Result<()> {
        let spare = self.0.with_extension("new");
        fs::write(&spare, serde_json::to_vec(&news)?)?;
        fs::rename(&spare, &self.0)
    }
}
