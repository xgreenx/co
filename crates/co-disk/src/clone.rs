//! The clone a build folder stands in: whose it is, and whether git keeps something of that folder.

use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{Command, CommandRunner, Env, GitDir, Repo, RunError};

/// How long git has for each question.
const DEADLINE: Duration = Duration::from_secs(60);

/// The files by which a package manager installs the same packages again.
const LOCKFILES: [&str; 4] = ["pnpm-lock.yaml", "package-lock.json", "yarn.lock", "bun.lock"];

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

    /// The folders in which git tracks a lockfile, from its top on.
    pub(crate) fn installs(&self) -> Result<Vec<PathBuf>, RunError> {
        let globs = LOCKFILES.map(|name| format!(":(glob)**/{name}"));
        let mut asked = vec!["ls-files", "-z", "--"];
        asked.extend(globs.iter().map(String::as_str));
        let printed = String::from_utf8_lossy(&self.git(&asked)?).into_owned();
        let mut folders: Vec<PathBuf> = printed
            .split_terminator('\0')
            .filter_map(|lockfile| Path::new(lockfile).parent().map(Path::to_owned))
            .collect();
        folders.dedup();
        Ok(folders)
    }

    /// Whether git tracks a lockfile in `folder`, and each one stands there as committed.
    pub(crate) fn installs_again(&self, folder: &Path) -> Result<bool, RunError> {
        let lockfiles = LOCKFILES.map(|name| folder.join(name).to_string_lossy().into_owned());
        let of_them = |asked: &[&str]| {
            let lockfiles = lockfiles.iter().map(String::as_str);
            self.git(&asked.iter().copied().chain(["--"]).chain(lockfiles).collect::<Vec<_>>())
        };
        Ok(!of_them(&["ls-files"])?.is_empty()
            && of_them(&["--no-optional-locks", "status", "--porcelain"])?.is_empty())
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>, RunError> {
        let argv = ["git"].iter().chain(args).map(|word| (*word).to_owned());
        let command = Command::new(argv, DEADLINE)
            .cwd(self.top)
            .env(Env::current().real().for_repo());
        Ok(self.runner.run(&command)?.checked()?.stdout)
    }
}
