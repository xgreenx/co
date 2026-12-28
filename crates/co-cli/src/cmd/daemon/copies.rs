//! The daemon's copies of the repositories: the folder `copies` of its state, with a folder in it for each use.

use std::path::PathBuf;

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
    /// What a repository names of others by their commits is built with it.
    Submodules,
}

impl CopyUse {
    /// Its folder in `copies`.
    fn name(self) -> &'static str {
        match self {
            CopyUse::Conflicts => "conflicts",
            CopyUse::Programs => "programs",
            CopyUse::Presses => "presses",
            CopyUse::Callers => "callers",
            CopyUse::Compares => "compares",
            CopyUse::Names => "names",
            CopyUse::Runs => "runs",
            CopyUse::Reverts => "reverts",
            CopyUse::Submodules => "submodules",
        }
    }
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
        self.state.join("copies").join(used.name())
    }
}
