//! The watcher's state between passes, kept in one JSON file replaced whole.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    Refuses,
    Replace as _,
};
use serde::{
    Serialize,
    de::DeserializeOwned,
};
use thiserror::Error;

/// The target of the event that names, as `path`, each state that did not read. The log for people leaves it out: whoever
/// opened the state says there what it means.
pub const UNREAD: &str = "co_watch::unread";

/// Why the watcher's state did not read or save.
#[derive(Debug, Error)]
pub enum StateError {
    /// The file did not read.
    #[error("the watcher's state {path} does not read: {error}")]
    Read {
        /// The state file.
        path: PathBuf,
        /// Why.
        error: io::Error,
    },
    /// The file read but holds no state of this shape.
    #[error("the watcher's state {path} does not read: {error}")]
    Shape {
        /// The state file.
        path: PathBuf,
        /// Why.
        error: serde_json::Error,
    },
    /// The new state did not save; the last saved one stands.
    #[error("the watcher's state {path} did not save: {error}")]
    Save {
        /// The state file.
        path: PathBuf,
        /// Why.
        error: io::Error,
    },
}

impl Refuses for StateError {}

impl StateError {
    /// The state that did not read by `line` of a log, as [`StateError::Read`] and [`StateError::Shape`] say it. It stands beside
    /// their words, for a log of a version that wrote no [`UNREAD`].
    pub fn unread(line: &str) -> Option<&Path> {
        let (_, state) = line.split_once("the watcher's state ")?;
        let (path, _) = state.split_once(" does not read: ")?;
        Some(Path::new(path))
    }
}

/// A state kept in the JSON file at `path`, and the state last saved there.
#[derive(Debug)]
pub struct StateFile<T> {
    path: PathBuf,
    saved: T,
}

impl<T: DeserializeOwned + Default> StateFile<T> {
    /// The state saved at `path`; the default state where none was saved yet.
    pub fn open(path: PathBuf) -> Result<StateFile<T>, StateError> {
        StateFile::read(path).inspect_err(|error| {
            if let StateError::Read { path, .. } | StateError::Shape { path, .. } = error
            {
                tracing::debug!(target: UNREAD, path = %path.display());
            }
        })
    }

    fn read(path: PathBuf) -> Result<StateFile<T>, StateError> {
        let saved = match fs::read(&path).if_there() {
            Ok(Some(bytes)) => {
                serde_json::from_slice(&bytes).map_err(|error| StateError::Shape {
                    path: path.clone(),
                    error,
                })?
            }
            Ok(None) => T::default(),
            Err(error) => return Err(StateError::Read { path, error }),
        };
        Ok(StateFile { path, saved })
    }

    /// The state saved at `path`. A file that does not read is told to `unread`, then set aside, and the default state
    /// takes its place.
    pub(crate) fn open_or_set_aside(
        path: PathBuf,
        unread: impl FnOnce(&StateError),
    ) -> Result<StateFile<T>, StateError> {
        StateFile::open(path.clone()).or_else(|error| {
            unread(&error);
            if let Err(error) = fs::rename(&path, path.with_extension("unread")) {
                tracing::error!(path = %path.display(), %error, "the state that does not read stands where it was");
            }
            StateFile::open(path)
        })
    }

    /// The default state, which the next save writes to `path` over what stands there.
    pub(crate) fn fresh(path: PathBuf) -> StateFile<T> {
        StateFile {
            path,
            saved: T::default(),
        }
    }

    /// The state last saved.
    pub fn state(&self) -> &T {
        &self.saved
    }
}

impl<T: Serialize + PartialEq + Clone> StateFile<T> {
    /// Saves `state` when it differs from the last one saved, and says whether it wrote. The file is replaced whole by
    /// a rename, so a watcher stopped halfway leaves the last state, never half of one.
    pub fn save(&mut self, state: &T) -> Result<bool, StateError> {
        if *state == self.saved {
            return Ok(false);
        }
        let failed = |error| StateError::Save {
            path: self.path.clone(),
            error,
        };
        let text =
            serde_json::to_vec(state).map_err(|error| failed(io::Error::other(error)))?;
        self.path.replace_with(&text).map_err(failed)?;
        self.saved = state.clone();
        Ok(true)
    }
}
