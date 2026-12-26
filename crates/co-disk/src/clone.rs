//! The clone a build folder stands in: whose it is, and whether git keeps something of that folder.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use co_core::{Command, CommandRunner, Env, GitDir, IfThere as _, Repo, RunError, Sha};
use co_run::{LentError, LentRepo};
use co_sys::PlainFile as _;

/// How long git has for each question.
const DEADLINE: Duration = Duration::from_secs(60);

/// The files by which a package manager installs the same packages again.
const LOCKFILES: [&str; 4] = ["pnpm-lock.yaml", "package-lock.json", "yarn.lock", "bun.lock"];

/// Why a clone did not answer.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CloneError {
    /// Its files did not read.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Git did not answer.
    #[error("git: {0}")]
    Git(#[from] RunError),
    /// Nothing borrows its objects.
    #[error(transparent)]
    Lent(#[from] LentError),
    /// Git did not name its index, its objects and its commit.
    #[error("git tells no commit of it")]
    Untold,
}

/// A git clone or a work tree of one.
pub(crate) struct Clone<'a> {
    pub(crate) top: &'a Path,
    pub(crate) runner: &'a dyn CommandRunner,
}

/// What git holds of a clone, read in a repository of `co`'s own, so no program that the clone names starts.
pub(crate) struct Kept<'a> {
    top: &'a Path,
    /// The clone's commit.
    head: Sha,
    lent: LentRepo<'a>,
}

impl<'a> Clone<'a> {
    /// The repository its `origin` names; none for a folder that is the top of no clone.
    pub(crate) fn origin(&self) -> Option<Repo> {
        let git = GitDir::of(self.top)?;
        (git.checkout() == self.top).then(|| git.origin())?
    }

    /// What git holds of it.
    pub(crate) fn kept(&self) -> Result<Kept<'a>, CloneError> {
        let git = format!("--git-dir={}", self.top.join(".git").display());
        // It opens no index and no file of the work tree, so it starts nothing.
        let asked = [
            &git,
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "index",
            "--git-path",
            "objects",
            "HEAD^{commit}",
        ];
        let command = Command::git(&asked, DEADLINE).cwd(self.top);
        let done = self
            .runner
            .run(&command.env(Env::current().real().own_git()))?
            .checked()?;
        let told = String::from_utf8_lossy(&done.stdout).into_owned();
        let [index, objects, head] = told.lines().collect::<Vec<_>>()[..] else {
            return Err(CloneError::Untold);
        };
        let head = head.parse().map_err(|_| CloneError::Untold)?;
        let lent = LentRepo::of(Path::new(objects), self.runner, DEADLINE)?;
        Ok(Kept {
            top: self.top,
            head,
            lent: lent.with_index(index.into()),
        })
    }
}

impl Kept<'_> {
    /// Whether git tracks something in `folder`.
    pub(crate) fn tracks(&self, folder: &Path) -> Result<bool, CloneError> {
        let within = folder.strip_prefix(self.top).unwrap_or(folder);
        let folder = format!(":(literal){}", within.display());
        Ok(!self.printed(&["ls-files", "-z", "--", &folder])?.is_empty())
    }

    /// The folders in which git tracks a lockfile, from its top on.
    pub(crate) fn installs(&self) -> Result<BTreeSet<PathBuf>, CloneError> {
        let globs = LOCKFILES.map(|name| format!(":(glob)**/{name}"));
        let mut asked = vec!["ls-files", "-z", "--"];
        asked.extend(globs.iter().map(String::as_str));
        let printed = String::from_utf8_lossy(&self.printed(&asked)?).into_owned();
        Ok(printed
            .split_terminator('\0')
            .map(Path::new)
            .filter(|lockfile| lockfile.components().all(|part| matches!(part, Component::Normal(_))))
            .filter_map(|lockfile| lockfile.parent().map(Path::to_owned))
            .collect())
    }

    /// Whether git tracks a lockfile in `folder`, and each one stands there as committed.
    pub(crate) fn installs_again(&self, folder: &Path) -> Result<bool, CloneError> {
        let Ok(within) = folder.strip_prefix(self.top) else {
            return Ok(false);
        };
        let mut tracked = false;
        for name in LOCKFILES {
            let lockfile = within.join(name).display().to_string();
            let stands = self.top.join(&lockfile);
            let [staged, committed] = [self.staged(&lockfile)?, self.committed(&lockfile)?];
            if staged != committed {
                return Ok(false);
            }
            let Some(blob) = committed else {
                if fs::symlink_metadata(&stands).if_there()?.is_some() {
                    return Ok(false);
                }
                continue;
            };
            // One that is gone, a link or not to be read does not stand there.
            let Ok(Some(mut file)) = stands.open_plain() else {
                return Ok(false);
            };
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            if bytes != self.printed(&["cat-file", "blob", &blob])? {
                return Ok(false);
            }
            tracked = true;
        }
        Ok(tracked)
    }

    /// The blob of `path` in the index; none where git tracks no file there.
    fn staged(&self, path: &str) -> Result<Option<String>, CloneError> {
        let path = format!(":(literal){path}");
        let printed = self.printed(&["ls-files", "-z", "--stage", "--", &path])?;
        // `<mode> <blob> <stage>`, a tab and the path.
        Ok(String::from_utf8_lossy(&printed).split(' ').nth(1).map(str::to_owned))
    }

    /// The same in the commit.
    fn committed(&self, path: &str) -> Result<Option<String>, CloneError> {
        let printed = self.printed(&["ls-tree", "-z", "--full-tree", self.head.as_str(), "--", path])?;
        // `<mode> blob <blob>`, a tab and the path.
        let printed = String::from_utf8_lossy(&printed).into_owned();
        let blob = printed.split(['\t', ' ']).nth(2);
        Ok(blob.map(str::to_owned))
    }

    fn printed(&self, words: &[&str]) -> Result<Vec<u8>, CloneError> {
        Ok(self.lent.git(words)?.checked()?.stdout)
    }
}
