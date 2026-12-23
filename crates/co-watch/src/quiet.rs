//! The slow build duty: keeps the file that slows this machine's builds as the staff log says, so the owner's press
//! stands until it is taken back there.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use co_store::roster::{FOLDER, Roster, RosterError};
use co_store::store::{CURRENT, Store};
use jiff::Timestamp;
use thiserror::Error;

use crate::duty::{Duty, Tell};

/// How long after a pass the next one looks, where no change of the log or the file brings it sooner.
const EVERY: Duration = Duration::from_secs(60);

/// The slow build duty over the file `file`.
pub struct SlowBuilds {
    /// The store whose staff log says how the builds go.
    pub store: Arc<Store>,
    /// The file that slows the builds while it stands.
    pub file: PathBuf,
}

/// Why the file is not as the log says.
#[derive(Debug, Error)]
pub enum SlowBuildsError {
    /// The staff log does not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The file was not looked at, written or removed.
    #[error("{path}: {source}", path = .path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl Duty for SlowBuilds {
    const NAME: &'static str = "slow-builds";
    type Told = ();
    type Error = SlowBuildsError;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.store.root().join(FOLDER).join(CURRENT), self.file.clone()]
    }

    /// Writes the file while the log's last word is slow, and removes one that is older than a last word of full speed: a
    /// file somebody writes by hand after that stays theirs.
    fn pass(&mut self, _: &mut (), _: Timestamp) -> Result<Vec<Tell>, SlowBuildsError> {
        let roster = Roster::of(&self.store)?;
        if let Some(last) = roster.quiet.last() {
            let kept = match last.on {
                true => self.write(),
                false => self.remove(last.at.into()),
            };
            kept.map_err(|source| SlowBuildsError::File {
                path: self.file.clone(),
                source,
            })?;
        }
        Ok(Vec::new())
    }
}

impl SlowBuilds {
    fn write(&self) -> io::Result<()> {
        match OpenOptions::new().write(true).create_new(true).open(&self.file) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            made => made.map(drop),
        }
    }

    /// Removes the file if it was last written before `since`: an empty one only, as the settings could name a file that
    /// holds something.
    fn remove(&self, since: Timestamp) -> io::Result<()> {
        let found = match fs::symlink_metadata(&self.file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            found => found?,
        };
        let written = Timestamp::try_from(found.modified()?).map_err(io::Error::other)?;
        match found.is_file() && found.len() == 0 && written < since {
            true => fs::remove_file(&self.file),
            false => Ok(()),
        }
    }
}
