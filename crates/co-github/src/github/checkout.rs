//! A local checkout of a repository, read through `git`: `Git` answers it live, a test double from maps.

use std::path::{
    Path,
    PathBuf,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    GitDir,
    ORIGIN_MAIN,
    RunError,
    Sha,
    company::{
        main_ref,
        remote,
    },
};

use crate::github::{
    Result,
    ancestry::{
        Ancestry,
        Holds,
    },
    error::GitHubError,
    process::{
        Run,
        Tool,
    },
    pull_request::PinState,
};

/// What `git` tells of the checkout a folder is in.
pub trait GitReads {
    /// The commit a revision names in the checkout, or None.
    fn commit(&self, cwd: &Path, rev: &str) -> Result<Option<Sha>>;
    /// Whether `commit` is on origin's main, read again after a fetch where it is not.
    fn pin_state(&self, cwd: &Path, commit: &Sha) -> Result<PinState>;
    /// The checkout's current branch; empty when detached.
    fn current_branch(&self, cwd: &Path) -> Result<String>;
}

/// How often a fetch of main begins again after another one moved origin/main under it.
const AGAIN: usize = 3;

/// A checkout whose origin/main is fetched.
pub trait FetchesMain {
    /// Runs `fetch`, which writes origin/main, and runs it again where it failed while another fetch moved that ref: git
    /// gives a ref up that changed since it looked, and at a push several of a company's programs fetch at once.
    fn fetches_main<E>(&self, fetch: impl Fn() -> Result<(), E>) -> Result<(), E>;
}

impl FetchesMain for Path {
    fn fetches_main<E>(&self, fetch: impl Fn() -> Result<(), E>) -> Result<(), E> {
        let stands = || GitDir::of(self).and_then(|git| git.commit(ORIGIN_MAIN));
        for _ in 0..AGAIN {
            let before = stands();
            let ended = fetch();
            if ended.is_ok() || stands() == before {
                return ended;
            }
        }
        fetch()
    }
}

/// The live `GitReads`: `git`, each call bounded by a deadline.
pub struct Git {
    git: Tool,
}

impl Git {
    /// The `git` at this path.
    pub fn new(git: impl Into<PathBuf>) -> Git {
        Git {
            git: Tool::new(git),
        }
    }

    fn command(&self, cwd: &Path, args: &[&str]) -> Command<'_> {
        self.git.command(args).cwd(cwd)
    }

    /// Each address that a push from `cwd` goes to: those of the remote `named`, else of the one that git chooses for the
    /// current branch. A text that names no remote is the address itself.
    pub fn push_addresses(&self, cwd: &Path, named: Option<&str>) -> Result<Vec<String>> {
        let remote = match named {
            Some(remote) => remote.to_owned(),
            None => self.push_remote(cwd)?,
        };
        let told = self
            .command(
                cwd,
                &["remote", "get-url", "--push", "--all", "--", &remote],
            )
            .within(&self.git.process)?;
        Ok(match told.ok() {
            true => told.stdout.lines().map(str::to_owned).collect(),
            // Git takes the text as the address itself.
            false => vec![remote],
        })
    }

    /// The remote that a push from `cwd` goes to where nobody names one: that of git's settings, else the only one there
    /// is, else `origin`.
    fn push_remote(&self, cwd: &Path) -> Result<String> {
        let branch = format!("refs/heads/{}", self.current_branch(cwd)?);
        let asks = ["for-each-ref", "--format=%(push:remotename)", &branch];
        let told = self.command(cwd, &asks).answer(&self.git.process)?;
        if let Some(set) = told.lines().next().filter(|remote| !remote.is_empty()) {
            return Ok(set.to_owned());
        }
        let remotes = self.command(cwd, &["remote"]).answer(&self.git.process)?;
        let mut remotes = remotes.lines();
        Ok(match (remotes.next(), remotes.next()) {
            (Some(only), None) => only.to_owned(),
            _ => "origin".to_owned(),
        })
    }

    fn pin_once(&self, cwd: &Path, commit: &Sha) -> Result<PinState> {
        if self.commit(cwd, commit.as_str())?.as_ref() != Some(commit) {
            return Ok(PinState::Unknown);
        }
        let held = At { git: self, cwd }
            .holds(main_ref(), commit.as_str())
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
        let named =
            At { git: self, cwd }
                .named(rev)
                .map_err(|source| GitHubError::Run {
                    command: format!("git rev-parse {rev} in {}", cwd.display()),
                    source,
                })?;
        let Some(printed) = named else {
            return Ok(None);
        };
        printed.parse().map(Some).map_err(|_| GitHubError::Shape {
            what: format!("the commit {rev} names in {}", cwd.display()),
            answer: printed,
        })
    }

    /// Checked in the clone, then, in a company with a remote, once more after fetching main, so a commit merged since the last fetch counts and a
    /// branch head never does.
    fn pin_state(&self, cwd: &Path, commit: &Sha) -> Result<PinState> {
        let state = self.pin_once(cwd, commit)?;
        if state == PinState::Merged || !remote() {
            return Ok(state);
        }
        // git moves origin/main at this fetch too, by the clone's own settings.
        cwd.fetches_main(|| {
            let fetched = self
                .command(cwd, &["fetch", "--quiet", "origin", "refs/heads/main"])
                .within(&self.git.process)?;
            match fetched.ok() {
                true => Ok(()),
                false => {
                    Err(fetched
                        .failed(format!("git fetch origin main in {}", cwd.display())))
                }
            }
        })?;
        self.pin_once(cwd, commit)
    }

    fn current_branch(&self, cwd: &Path) -> Result<String> {
        let printed = self
            .command(cwd, &["branch", "--show-current"])
            .answer(&self.git.process)?;
        Ok(printed.trim().to_owned())
    }
}
