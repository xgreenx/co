//! The folder in which one line of work builds on the machine that runs it. It keeps what was built, and its files become
//! those of each run in turn.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    CommandRunner,
    IfThere as _,
    RunError,
    Sha,
};

use super::git::DEADLINE;
use crate::lent::{
    LentError,
    LentRepo,
};

/// What each later git stops at below `.git`: the locks of one that was killed, and settings that a run may have damaged.
const STOPS: [&str; 4] = ["config", "config.lock", "index.lock", "HEAD.lock"];

/// Who made the commit of a run's files, and when: the same files are the same commit, so a build script that asks for it
/// builds nothing anew.
const MADE: &str = "co <co@localhost> 0 +0000";

/// A folder with the files of a run. Its commit holds them, for git and for a build script that asks. Only one may be open for a
/// folder at a time.
pub struct RunFolder<'a> {
    top: PathBuf,
    repo: LentRepo<'a>,
    held: Option<Sha>,
}

/// Why a folder does not take the files of a run.
#[derive(Debug, thiserror::Error)]
pub enum RunFolderError {
    /// It is not there and can't be made, or a lock of git's stays in it.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// What the system says.
        source: io::Error,
    },
    /// Its repository does not read.
    #[error(transparent)]
    Repo(#[from] LentError),
    /// Git does not take the pack, or does not lay its files.
    #[error(transparent)]
    Git(#[from] RunError),
}

impl RunFolderError {
    fn at(path: &Path) -> impl FnOnce(io::Error) -> RunFolderError {
        let path = path.to_owned();
        move |source| RunFolderError::Io { path, source }
    }
}

impl<'a> RunFolder<'a> {
    /// The one at `top`, made where there is none.
    pub fn open(
        top: &Path,
        runner: &'a dyn CommandRunner,
    ) -> Result<RunFolder<'a>, RunFolderError> {
        fs::create_dir_all(top).map_err(RunFolderError::at(top))?;
        for stop in STOPS {
            let stop = top.join(".git").join(stop);
            fs::remove_file(&stop)
                .if_there()
                .map_err(RunFolderError::at(&stop))?;
        }
        let empty = LentRepo::empty(runner, DEADLINE)?;
        // One that is there gets new settings and keeps all else.
        let made = ["init", "--quiet", "--template="];
        empty.asks_in(top, &made)?.checked()?;
        let (borrows, commit) = empty.borrows_of(top)?;
        let held = commit.map(|commit| {
            let name = format!("{commit}^{{tree}}");
            borrows.git(&["rev-parse", "--quiet", "--verify", &name])
        });
        // The files come whole into a folder whose commit is lost.
        let held = held.transpose()?.and_then(|told| {
            let tree = String::from_utf8_lossy(&told.stdout);
            tree.trim().parse().ok()
        });
        Ok(RunFolder {
            top: top.to_owned(),
            repo: empty.writes_to(top),
            held,
        })
    }

    /// The tree of the last run, all of whose objects are there.
    pub fn held(&self) -> Option<&Sha> {
        self.held.as_ref()
    }

    /// The ids of what stands at `paths` in `commit`, in their order: a file's or a whole folder's. None where nothing does.
    pub(crate) fn ids(
        &self,
        commit: &Sha,
        paths: &[&Path],
    ) -> Result<Vec<Option<Sha>>, RunFolderError> {
        let asked = paths.iter().map(|path| match path.to_str() {
            Some(".") => format!("{commit}^{{tree}}\n"),
            _ => format!("{commit}:{}\n", path.display()),
        });
        let words = ["cat-file", "--batch-check=%(objectname)"];
        let told = self
            .repo
            .fed(&words, asked.collect::<String>())?
            .checked()?;
        let told = String::from_utf8_lossy(&told.stdout);
        Ok(told.lines().map(|line| line.parse().ok()).collect())
    }

    /// Makes its files those of `tree`, for which `pack` brings what it lacked. A file that is equal is not written, so nothing
    /// is built anew for it. What the repository ignores stays, as what was built does; any other file goes. Gives their commit.
    pub fn lay(&mut self, tree: &Sha, pack: Vec<u8>) -> Result<Sha, RunFolderError> {
        let git = |words: &[&str]| self.repo.git(words)?.checked();
        self.repo.fed(&["index-pack", "--stdin"], pack)?.checked()?;
        let commit = format!(
            "tree {tree}\nauthor {MADE}\ncommitter {MADE}\n\nThe files of a run\n"
        );
        let writes = ["hash-object", "-t", "commit", "-w", "--stdin"];
        let commit = self.repo.fed(&writes, commit)?.checked()?.stdout;
        let commit = String::from_utf8_lossy(&commit);
        let made: Sha = commit.trim().parse().map_err(|_| LentError::Untold)?;
        let commit = made.as_str();
        // It answers with a failure where a file differs, which the next one mends. Without it, git writes each file of a
        // copied folder anew, and all is built again.
        self.repo.git(&["update-index", "-q", "--refresh"])?;
        git(&["read-tree", "--reset", "-u", commit])?;
        // It stands on no branch: a run may have made one.
        let holds = ["update-ref", "--no-deref", "HEAD", commit];
        self.repo.asks_in(&self.top, &holds)?.checked()?;
        self.held = Some(tree.clone());
        let cleans = ["-c", "core.excludesFile=/dev/null", "clean", "-ffdq"];
        if let Err(error) = git(&cleans) {
            tracing::warn!(%error, "a file that no run brought stays in its folder");
        }
        // Each run leaves a pack. Git counts as needed what this commit holds: the empty repository names no other.
        let packs = ["-c", "gc.autoDetach=false", "gc", "--auto", "--quiet"];
        if let Err(error) = git(&holds).and_then(|_| git(&packs)) {
            tracing::warn!(%error, "the packs of earlier runs stay in their folder");
        }
        Ok(made)
    }
}
