//! A local checkout of a repository, read through `git`: `Git` answers it live, a test double from maps.

use std::path::{Path, PathBuf};

use co_core::{Command, CommandRunner, Done, RunError, Sha};

use crate::github::Result;
use crate::github::ancestry::{Ancestry, Holds};
use crate::github::error::GitHubError;
use crate::github::process::{Run, Tool};
use crate::github::pull_request::PinState;

/// origin's main as last fetched, by its full name: git reads `origin/main` as a tag or a local branch first.
pub const ORIGIN_MAIN: &str = "refs/remotes/origin/main";

/// What `git` tells of the checkout a folder is in.
pub trait GitReads {
    /// The commit a revision names in the checkout, or None.
    fn commit(&self, cwd: &Path, rev: &str) -> Result<Option<Sha>>;
    /// Whether `commit` is on origin's main, read again after a fetch where it is not.
    fn pin_state(&self, cwd: &Path, commit: &Sha) -> Result<PinState>;
    /// The checkout's current branch; empty when detached.
    fn current_branch(&self, cwd: &Path) -> Result<String>;
}

/// The live `GitReads`: `git`, each call bounded by a deadline.
pub struct Git {
    git: Tool,
}

impl Git {
    /// The `git` at this path.
    pub fn new(git: impl Into<PathBuf>) -> Git {
        Git { git: Tool::new(git) }
    }

    fn command(&self, cwd: &Path, args: &[&str]) -> Command<'_> {
        self.git.command(args).cwd(cwd)
    }

    fn pin_once(&self, cwd: &Path, commit: &Sha) -> Result<PinState> {
        if self.commit(cwd, commit.as_str())?.as_ref() != Some(commit) {
            return Ok(PinState::Unknown);
        }
        let held = At { git: self, cwd }
            .holds(ORIGIN_MAIN, commit.as_str())
            .map_err(|source| GitHubError::Run {
                command: format!("git merge-base in {}", cwd.display()),
                source,
            })?;
        Ok(match held {
            Holds::Yes => PinState::Merged,
            Holds::No | Holds::NotHere => PinState::Unmerged,
        })
    }
}

/// The checkout a folder is in, as `git` reads it.
struct At<'g> {
    git: &'g Git,
    cwd: &'g Path,
}

impl Ancestry for At<'_> {
    fn ran(&self, args: &[&str]) -> std::result::Result<Done, RunError> {
        self.git.git.process.run(&self.git.command(self.cwd, args))
    }
}

impl GitReads for Git {
    fn commit(&self, cwd: &Path, rev: &str) -> Result<Option<Sha>> {
        let named = format!("{rev}^{{commit}}");
        let command = self.command(cwd, &["rev-parse", "--verify", "--quiet", &named]);
        let done = command.within(&self.git.process)?;
        match done.code {
            Some(0) => {}
            Some(1) => return Ok(None),
            _ => {
                return Err(GitHubError::Failed {
                    command: format!("{} in {}", command.line(), cwd.display()),
                    stderr: done.stderr.trim().to_owned(),
                });
            }
        }
        let printed = done.stdout.trim();
        printed.parse().map(Some).map_err(|_| GitHubError::Shape {
            what: format!("the commit {rev} names in {}", cwd.display()),
            answer: printed.to_owned(),
        })
    }

    /// Checked in the clone, then once more after fetching main, so a commit merged since the last fetch counts and a
    /// branch head never does.
    fn pin_state(&self, cwd: &Path, commit: &Sha) -> Result<PinState> {
        let state = self.pin_once(cwd, commit)?;
        if state == PinState::Merged {
            return Ok(state);
        }
        let fetched = self
            .command(cwd, &["fetch", "--quiet", "origin", "refs/heads/main"])
            .within(&self.git.process)?;
        if !fetched.ok() {
            return Err(GitHubError::Failed {
                command: format!("git fetch origin main in {}", cwd.display()),
                stderr: fetched.stderr.trim().to_owned(),
            });
        }
        self.pin_once(cwd, commit)
    }

    fn current_branch(&self, cwd: &Path) -> Result<String> {
        let printed = self
            .command(cwd, &["branch", "--show-current"])
            .answer(&self.git.process)?;
        Ok(printed.trim().to_owned())
    }
}
