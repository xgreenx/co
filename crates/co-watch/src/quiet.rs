//! The slow build duty: keeps the file that slows this machine's builds as the staff log says, so the owner's press
//! stands until it is taken back there.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::IfThere as _;
use co_store::{
    roster::{
        FOLDER,
        RosterError,
    },
    store::{
        CURRENT,
        ReadStore,
    },
};
use jiff::Timestamp;
use thiserror::Error;

use crate::duty::{
    Duty,
    Tell,
};

/// How long after a pass the next one looks, where no change of the log or the file brings it sooner.
const EVERY: Duration = Duration::from_secs(60);

/// The slow build duty over the file `file`.
pub struct SlowBuilds {
    /// The store whose staff log says how the builds go.
    pub store: Arc<ReadStore>,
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
    const EVERY: Duration = EVERY;
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = ();
    type Error = SlowBuildsError;

    fn follows(&self) -> Vec<PathBuf> {
        vec![
            self.store.root().join(FOLDER).join(CURRENT),
            self.file.clone(),
        ]
    }

    /// Writes the file while the log's last word is slow, and removes one that is no newer than a last word of full speed:
    /// a file somebody writes by hand after that stays theirs.
    fn pass(&mut self, _: &mut (), _: Timestamp) -> Result<Vec<Tell>, SlowBuildsError> {
        let roster = self.store.roster()?;
        if let Some(last) = roster.quiet.last() {
            let kept = match last.on {
                true => self.write(last.at.into()),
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
    /// Has the file stand, with the time of the word it follows, `said`: the time of the pass could be later than the next
    /// word, which would then take the file for one written by hand.
    fn write(&self, said: Timestamp) -> io::Result<()> {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.file)
        {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made?.set_modified(said.into()),
        }
        match self.written()? {
            Some(written) if written > said => {
                let file = OpenOptions::new().write(true).open(&self.file)?;
                file.set_modified(said.into())
            }
            _ => Ok(()),
        }
    }

    /// Removes the file unless it was written after `since`.
    fn remove(&self, since: Timestamp) -> io::Result<()> {
        match self.written()? {
            Some(written) if written <= since => fs::remove_file(&self.file),
            _ => Ok(()),
        }
    }

    /// When the file was last written; none without one, and for one that holds something, which the settings could name by
    /// mistake.
    fn written(&self) -> io::Result<Option<Timestamp>> {
        let Some(found) = fs::symlink_metadata(&self.file).if_there()? else {
            return Ok(None);
        };
        if !found.is_file() || found.len() > 0 {
            return Ok(None);
        }
        let written = found.modified()?;
        written.try_into().map(Some).map_err(io::Error::other)
    }
}
