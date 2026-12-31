//! The copies of the repositories that `co` keeps: the folder `copies` of the daemon's state, or of what a merging command
//! writes, with a folder in it for each use.

use std::path::{
    Path,
    PathBuf,
};

use co_core::Repo;
use co_github::Mirrors;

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
    /// A revert is tried: for a press in the daemon's copies, for a command that merges in its own.
    Reverts,
    /// The commits of a push are looked up on our branches.
    Pushes,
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
            CopyUse::Pushes => "pushes",
        }
    }
}

/// The folders of the copies in one folder: the daemon's state, or the one beside the acts' locks that a merging command
/// writes.
#[derive(Clone, Debug)]
pub struct StateCopies {
    state: PathBuf,
}

impl StateCopies {
    /// Those in the folder `state`.
    pub fn of(state: PathBuf) -> StateCopies {
        StateCopies { state }
    }

    /// The copy of `repo` that the daemon follows callers by, where there is one.
    pub fn read_by(&self, repo: &Repo) -> Option<PathBuf> {
        let copy = Mirrors::git_dir(&self.at(CopyUse::Callers), repo);
        copy.is_dir().then_some(copy)
    }

    /// The repository whose copy [`StateCopies::read_by`] is `folder`; none for any other folder.
    pub fn read_at(&self, folder: &Path) -> Option<Repo> {
        let below = folder.strip_prefix(self.at(CopyUse::Callers)).ok()?;
        let repo = below.with_extension("").to_str()?.parse().ok()?;
        (self.read_by(&repo)? == folder).then_some(repo)
    }

    /// The folder of the copies for `used`.
    pub fn at(&self, used: CopyUse) -> PathBuf {
        self.state.join("copies").join(used.name())
    }
}
