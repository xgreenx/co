//! The clone a build folder stands in: whose it is, and whether another place holds all of it.

use std::path::Path;
use std::time::Duration;

use co_core::{Command, CommandRunner, Env, GitDir, Repo, RunError};

/// How long git has for each question.
const DEADLINE: Duration = Duration::from_secs(60);

/// A git clone or a work tree of one.
pub(crate) struct Clone<'a> {
    pub(crate) top: &'a Path,
    pub(crate) runner: &'a dyn CommandRunner,
}

impl Clone<'_> {
    /// The repository its `origin` names; none for a folder that is the top of no clone.
    pub(crate) fn origin(&self) -> Option<Repo> {
        let git = GitDir::of(self.top)?;
        (git.checkout() == self.top).then(|| git.origin())?
    }

    /// Whether git tracks something in `folder`.
    pub(crate) fn tracks(&self, folder: &Path) -> Result<bool, RunError> {
        let folder = folder.to_string_lossy();
        Ok(!self.git(&["ls-files", "--", &folder])?.is_empty())
    }

    /// Whether a file has a change that no commit holds, or a commit of it stands on no remote.
    pub(crate) fn unsaved(&self) -> Result<bool, RunError> {
        let changed = self.git(&["--no-optional-locks", "status", "--porcelain"])?;
        if !changed.is_empty() {
            return Ok(true);
        }
        let unpushed = self.git(&["rev-list", "--max-count=1", "HEAD", "--branches", "--not", "--remotes"])?;
        Ok(!unpushed.is_empty())
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>, RunError> {
        let argv = ["git"].iter().chain(args).map(|word| (*word).to_owned());
        let command = Command::new(argv, DEADLINE)
            .cwd(self.top)
            .env(Env::current().real().for_repo());
        Ok(self.runner.run(&command)?.checked()?.stdout)
    }
}
