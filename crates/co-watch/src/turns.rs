//! Whose index is built next: a line of the open requests and one of the main branches, on disk, so that it outlives the
//! daemon.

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
    PullRequestRef,
    Replace as _,
    Repo,
};
use serde::{
    Deserialize,
    Serialize,
};

/// The file below the daemon's folder.
const FILE: &str = "index-turns.json";

/// Who waits, the longest first. Whoever's build begins goes to the end, so that one which never ends keeps no other back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Line<T>(Vec<T>);

impl<T> Default for Line<T> {
    fn default() -> Line<T> {
        Line(Vec::new())
    }
}

impl<T: Clone + PartialEq> Line<T> {
    /// Has each of `waiting` that does not stand in it yet stand at its end.
    pub fn join(&mut self, waiting: &[T]) {
        for one in waiting {
            if !self.0.contains(one) {
                self.0.push(one.clone());
            }
        }
    }

    /// Lets go whoever is not among `waiting`.
    pub fn keep_only(&mut self, waiting: &[T]) {
        self.0.retain(|one| waiting.contains(one));
    }

    /// Has `one`, whose build begins, stand at its end.
    pub fn begins(&mut self, one: &T) {
        self.0.retain(|other| other != one);
        self.0.push(one.clone());
    }

    /// Those that stand in it, the next first.
    pub fn waiting(&self) -> &[T] {
        &self.0
    }
}

/// Both lines.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turns {
    /// The open requests of ours whose head has no index.
    pub requests: Line<PullRequestRef>,
    /// The repositories whose main branch is followed.
    pub mains: Line<Repo>,
}

/// The form of the file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Written {
    V1(Turns),
}

impl Turns {
    /// Those kept below `state`. A file that does not read costs the order alone, so new lines begin.
    pub fn of(state: &Path) -> io::Result<Turns> {
        let path = Turns::path(state);
        let Some(text) = fs::read(&path).if_there()? else {
            return Ok(Turns::default());
        };
        Ok(match serde_json::from_slice(&text) {
            Ok(Written::V1(turns)) => turns,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "the order of the builds begins anew");
                Turns::default()
            }
        })
    }

    /// Keeps them below `state`.
    pub fn keep(&self, state: &Path) -> io::Result<()> {
        let text = serde_json::to_vec(&Written::V1(self.clone()))?;
        Turns::path(state).replace_with(&text)
    }

    fn path(state: &Path) -> PathBuf {
        state.join(FILE)
    }
}
