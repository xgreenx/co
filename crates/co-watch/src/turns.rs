//! Whose index is built next: a line of the open requests and one of the main branches, on disk, so that it outlives the
//! daemon.

use std::path::Path;

use co_core::{
    PullRequestRef,
    Repo,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::state::{
    StateError,
    StateFile,
};

/// The file below the daemon's folder.
const FILE: &str = "index-turns.json";

/// Who waits, the longest first. Whoever's build begins goes to the end, so that one which never ends keeps no other back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Line<T>(Vec<T>);

impl<T> Default for Line<T> {
    fn default() -> Line<T> {
        Line(Vec::new())
    }
}

impl<T: Clone + PartialEq> Line<T> {
    /// Has each of `waiting` that does not stand in it yet stand at its end.
    pub(crate) fn join(&mut self, waiting: &[T]) {
        for one in waiting {
            if !self.0.contains(one) {
                self.0.push(one.clone());
            }
        }
    }

    /// Lets go whoever is not among `waiting`.
    pub(crate) fn keep_only(&mut self, waiting: &[T]) {
        self.0.retain(|one| waiting.contains(one));
    }

    /// Has `one`, whose build begins, stand at its end.
    pub(crate) fn begins(&mut self, one: &T) {
        self.0.retain(|other| other != one);
        self.0.push(one.clone());
    }

    /// Those that stand in it, the next first.
    pub(crate) fn waiting(&self) -> &[T] {
        &self.0
    }
}

/// Both lines.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Lines {
    /// The open requests of ours whose head has no index.
    pub(crate) requests: Line<PullRequestRef>,
    /// The repositories whose main branch is followed.
    pub(crate) mains: Line<Repo>,
}

/// The lines, and the file that keeps them.
pub(crate) struct Turns {
    pub(crate) lines: Lines,
    file: StateFile<Lines>,
}

impl Turns {
    /// Those kept below `state`. A file that does not read costs the order alone, so new lines begin.
    pub(crate) fn of(state: &Path) -> Result<Turns, StateError> {
        let file: StateFile<Lines> =
            StateFile::open_or_set_aside(state.join(FILE), |error| {
                tracing::warn!(%error, "the order of the builds begins anew");
            })?;
        Ok(Turns {
            lines: file.state().clone(),
            file,
        })
    }

    /// Keeps them as they are now.
    pub(crate) fn save(&mut self) -> Result<(), StateError> {
        self.file.save(&self.lines).map(drop)
    }
}
