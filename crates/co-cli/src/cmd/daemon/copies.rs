//! The daemon's copies of the repositories: the folder `copies` of its state, with a folder in it for each use.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use co_core::IfThere as _;
use co_sys::OwnFolder as _;

/// What copies are for. Each use has its own, since a fetch moves the refs that another use reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyUse {
    /// Merges are tried for conflicts, and what a member is given is read.
    Conflicts,
    /// The daemon's own program is compared with what `main` holds.
    Programs,
    /// A press on a mended pull request is judged.
    Presses,
    /// The callers of what a request changes are told.
    Callers,
    /// Two commits of a request are compared.
    Compares,
    /// The scripts and texts of a project's other repositories are searched for a name.
    Names,
    /// A run's workflows are read before it starts again.
    Runs,
    /// A revert is tried, for a press and for a command that merges.
    Reverts,
}

impl CopyUse {
    /// Every use.
    pub const ALL: [CopyUse; 8] = [
        CopyUse::Conflicts,
        CopyUse::Programs,
        CopyUse::Presses,
        CopyUse::Callers,
        CopyUse::Compares,
        CopyUse::Names,
        CopyUse::Runs,
        CopyUse::Reverts,
    ];

    /// Its folder in `copies`, and the folder of the state that versions up to 0.8 keep it in; none for a use that they
    /// do not have.
    fn names(self) -> (&'static str, Option<&'static str>) {
        match self {
            CopyUse::Conflicts => ("conflicts", Some("mirrors")),
            CopyUse::Programs => ("programs", Some("program-mirrors")),
            CopyUse::Presses => ("presses", Some("pressed-mirrors")),
            CopyUse::Callers => ("callers", Some("traced-mirrors")),
            CopyUse::Compares => ("compares", Some("compared")),
            CopyUse::Names => ("names", None),
            CopyUse::Runs => ("runs", Some("run-heads")),
            CopyUse::Reverts => ("reverts", Some("reverts")),
        }
    }
}

/// Why a folder of copies stays where it is.
#[derive(Debug, thiserror::Error)]
pub enum Unmoved {
    /// A link stands in a folder's place, and what it leads to is not the daemon's.
    #[error("{} is no folder of the daemon's: a link or a file stands there", .0.display())]
    NoFolder(PathBuf),
    /// Both stand: the new one counts.
    #[error("{} is read no more, {} stands in its place: it can be deleted", .old.display(), .new.display())]
    Both {
        /// The folder that is read no more.
        old: PathBuf,
        /// The one that counts.
        new: PathBuf,
    },
    /// The system refused.
    #[error("{}: {error}", .path.display())]
    Failed {
        /// The folder.
        path: PathBuf,
        /// Why.
        error: io::Error,
    },
}

/// The folders of the copies in one daemon's state.
#[derive(Clone, Debug)]
pub struct StateCopies {
    state: PathBuf,
}

impl StateCopies {
    /// Those in the state folder `state`.
    pub fn of(state: PathBuf) -> StateCopies {
        StateCopies { state }
    }

    /// The folder of the copies for `used`.
    pub fn at(&self, used: CopyUse) -> PathBuf {
        self.folder().join(used.names().0)
    }

    /// Moves each folder of an older version to its place here, and says which stay. For the daemon that holds the
    /// writer lock: no other one fetches into them then. A command that tries a revert meanwhile is refused by git, and
    /// merges nothing.
    pub fn take_over(&self) -> Vec<Unmoved> {
        if let Err(unmoved) = StateCopies::stands(&self.folder()) {
            return vec![unmoved];
        }
        let moved = CopyUse::ALL.into_iter().map(|used| self.takes(used));
        moved.filter_map(Result::err).collect()
    }

    fn takes(&self, used: CopyUse) -> Result<(), Unmoved> {
        let Some(old) = used.names().1 else {
            return Ok(());
        };
        let (old, new) = (self.state.join(old), self.at(used));
        if !StateCopies::stands(&old)? {
            return Ok(());
        }
        if StateCopies::stands(&new)? {
            return Err(Unmoved::Both { old, new });
        }
        let moved = self.folder().make_own().and_then(|()| fs::rename(&old, &new));
        moved.map_err(|error| Unmoved::Failed { path: old, error })
    }

    fn folder(&self) -> PathBuf {
        self.state.join("copies")
    }

    /// Whether a folder stands at `path`, following no link.
    fn stands(path: &Path) -> Result<bool, Unmoved> {
        let there = fs::symlink_metadata(path).if_there();
        match there {
            Ok(None) => Ok(false),
            Ok(Some(about)) if about.is_dir() => Ok(true),
            Ok(Some(_)) => Err(Unmoved::NoFolder(path.to_owned())),
            Err(error) => Err(Unmoved::Failed {
                path: path.to_owned(),
                error,
            }),
        }
    }
}
