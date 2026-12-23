//! The watcher's state between passes, kept in one JSON file replaced whole.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use co_core::{Home, Refusal, Replace as _};
use co_session::session::SessionId;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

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

impl From<StateError> for Refusal {
    fn from(error: StateError) -> Refusal {
        Refusal::new(error.to_string())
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
        let saved = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| StateError::Shape {
                path: path.clone(),
                error,
            })?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => T::default(),
            Err(error) => return Err(StateError::Read { path, error }),
        };
        Ok(StateFile { path, saved })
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
        let text = serde_json::to_vec(state).map_err(|error| failed(io::Error::other(error)))?;
        self.path.replace_with(&text).map_err(failed)?;
        self.saved = state.clone();
        Ok(true)
    }
}

/// What another command reads of the watcher's `woken.json`: the Claude session each member last ran in, and each
/// wake not ended yet. It is read only, never saved: the file also holds what the watcher alone keeps, which a save of
/// this would drop.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WatchState {
    /// The Claude session each member last ran in, by member.
    #[serde(default)]
    pub resumed: BTreeMap<String, SessionId>,
    /// Each wake not ended yet, by member.
    #[serde(default)]
    pub wakes: BTreeMap<String, RunningWake>,
}

/// A wake not ended yet, as the watcher recorded it when it claimed it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RunningWake {
    /// The messages it was woken for.
    pub unread: Vec<String>,
    /// The Claude session it resumes.
    pub claude: Option<SessionId>,
    /// The folder it runs in.
    pub cwd: PathBuf,
    /// Whether a hold asked it to end.
    #[serde(default)]
    pub held: bool,
}

impl WatchState {
    /// The watcher's state file in `home`.
    pub fn file(home: &Home) -> PathBuf {
        home.watcher().join("woken.json")
    }

    /// The state at `path`, as the watcher last replaced it whole; a watcher that never ran holds nothing.
    pub fn read(path: &Path) -> Result<WatchState, StateError> {
        Ok(StateFile::open(path.to_owned())?.saved)
    }
}
