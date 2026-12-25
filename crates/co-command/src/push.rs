//! A push to a repository strangers read: git gets a login for it only in a clone whose hook searches what it sends.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{Build, Command, CommandRunner as _, Env, Refuses, Repo, RepoError, RunError, System};
use thiserror::Error;

use crate::ghapp::{AppError, Fields};
use crate::shim::Public;

/// How long git has to tell a setting.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The hooks that a clone of a repository strangers read runs before a push.
#[derive(Clone, Debug)]
pub struct PushSearch {
    /// Those repositories; none where the company has none.
    public: Option<Public>,
    /// The folder of the hooks.
    hooks: PathBuf,
}

/// Why git gets no login.
#[derive(Debug, Error)]
pub enum Unsearched {
    /// The request doesn't read.
    #[error(transparent)]
    Request(#[from] AppError),
    /// git doesn't say which hooks it runs.
    #[error("a push to {repo} needs its search, and git does not say which hooks it runs: {source}")]
    Unasked {
        /// The repository.
        repo: Repo,
        /// Why not.
        source: RunError,
    },
    /// The clone runs other hooks, or none.
    #[error(
        "a push to {repo} needs its search: `git config core.hooksPath` has to name {}, with its `pre-push`; `co shims` \
         says which setting is missing",
        hooks.display()
    )]
    OtherHooks {
        /// The repository.
        repo: Repo,
        /// The folder it has to name.
        hooks: PathBuf,
    },
}

impl Refuses for Unsearched {}

impl PushSearch {
    /// `public`, whose clones run the hooks in `hooks`.
    pub fn new(public: Option<Public>, hooks: impl Into<PathBuf>) -> PushSearch {
        PushSearch {
            public,
            hooks: hooks.into(),
        }
    }

    /// The company's, with the hooks in `build`.
    pub fn of(build: &Build) -> Result<PushSearch, RepoError> {
        Ok(PushSearch::new(
            Public::of(build)?,
            build.path().join("git-hooks/program"),
        ))
    }

    /// Refuses `request`, which git makes for a login in the folder `cwd` with the variables `env`, where the hooks
    /// don't run at a push to its repository. A read of such a repository asks for no login.
    pub fn check(&self, request: &str, cwd: &Path, env: &Env) -> Result<(), Unsearched> {
        let Some(name) = Fields::of(request).github_repo()? else {
            return Ok(());
        };
        let repo: Repo = name.parse().map_err(|_| AppError::NoPath)?;
        if !self.public.as_ref().is_some_and(|public| public.holds(&repo)) {
            return Ok(());
        }
        let asks = ["git", "config", "--type=path", "--get", "core.hooksPath"].map(str::to_owned);
        let command = Command::new(asks, TIMEOUT).cwd(cwd).env(env.clone().real());
        let told = match System::default().run(&command) {
            Ok(done) => String::from_utf8_lossy(&done.stdout).trim_end().to_owned(),
            Err(source) => return Err(Unsearched::Unasked { repo, source }),
        };
        match !told.is_empty() && self.runs_from(&cwd.join(told)).unwrap_or(false) {
            true => Ok(()),
            false => Err(Unsearched::OtherHooks {
                repo,
                hooks: self.hooks.clone(),
            }),
        }
    }

    /// Whether `folder` is the hooks' own, with a `pre-push` that git runs.
    fn runs_from(&self, folder: &Path) -> io::Result<bool> {
        let hook = fs::metadata(self.hooks.join("pre-push"))?;
        let runs = hook.is_file() && hook.permissions().mode() & 0o111 != 0;
        Ok(runs && fs::canonicalize(folder)? == fs::canonicalize(&self.hooks)?)
    }
}
