//! origin's main in the main checkout: the pin of a card read now, or of a task opened now.

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use co_core::{Clock, Command, CommandRunner, Config, Env, GitDir, Refusal, System};
use co_github::github::checkout::ORIGIN_MAIN;
use co_github::{Git, GitReads};
use jiff::Timestamp;

/// How long a fetch of main's head, or a read of it, may take.
const FETCH: Duration = Duration::from_secs(60);

/// origin's main in the main checkout, read with the real git and gh.
pub struct MainHead<'m> {
    git: Git,
    env: Env,
    main: &'m Path,
}

impl<'m> MainHead<'m> {
    /// origin's main in `main`, read with the real tools `env` finds.
    pub fn of(env: &Env, main: &'m Path) -> MainHead<'m> {
        let real = env.clone().real();
        let tool = |name: &str| real.which_real(name, main).unwrap_or_else(|| PathBuf::from(name));
        MainHead {
            git: Git::new(tool("git")),
            env: real.for_repo(),
            main,
        }
    }

    /// The git that reads the checkout.
    pub(crate) fn git(&self) -> &Git {
        &self.git
    }

    /// The commit origin/main names, fetched first only when the checkout has none: a card's pin. The checkout's ref
    /// files answer it, and git only where they do not.
    pub fn pin(&self) -> Result<String, Refusal> {
        if let Some(head) = GitDir::of(self.main).and_then(|git| git.commit(ORIGIN_MAIN)) {
            return Ok(head.into());
        }
        if let Ok(Some(head)) = self.git.commit(self.main, ORIGIN_MAIN) {
            return Ok(head.into());
        }
        self.fetched()
    }

    /// The commit origin/main names after a fetch now: a new task's pin.
    pub(crate) fn fetched(&self) -> Result<String, Refusal> {
        self.newest()
            .map_err(|e| Refusal::new(format!("{e}: fetch it, or pass --pin <commit>")))
    }

    /// The text of the file at `path`, from the checkout's root, in origin/main after a fetch now: what the working
    /// tree holds of it does not count.
    pub fn file(&self, path: &str) -> Result<String, Refusal> {
        let head = self.newest()?;
        let argv = ["git", "show", &format!("{head}:{path}")].map(String::from);
        let show = Command::new(argv, FETCH).cwd(self.main).env(self.env.clone());
        let unread = |why: &dyn Display| Refusal::new(format!("cannot read {path} in origin/main: {why}"));
        let done = System::default().run(&show).and_then(|done| done.checked());
        let done = done.map_err(|e| unread(&e))?;
        String::from_utf8(done.stdout).map_err(|e| unread(&e))
    }

    /// `config` with the merge gate that the newest commit of origin/main holds. Who may merge is what reviewers let
    /// into main: an edit in the main checkout's folder gives no one a merge.
    pub fn gated(&self, config: &Config) -> Result<Config, Refusal> {
        let approvals = self.file("build/approvals.toml")?;
        Ok(config.with_merge_gate(&approvals)?)
    }

    fn newest(&self) -> Result<String, Refusal> {
        let argv = ["git", "fetch", "--quiet", "origin", "refs/heads/main"].map(String::from);
        let fetch = Command::new(argv, FETCH).cwd(self.main).env(self.env.clone());
        System::default()
            .run(&fetch)
            .and_then(|done| done.checked())
            .map_err(|e| Refusal::new(format!("cannot fetch origin main: {e}")))?;
        let head = self.git.commit(self.main, ORIGIN_MAIN);
        let head = head.inspect_err(|error| tracing::warn!(%error, "origin/main does not read"));
        head.ok()
            .flatten()
            .map(String::from)
            .ok_or_else(|| Refusal::new("origin/main is unreadable in the main checkout"))
    }
}

/// The merge gate of origin/main for a reader of many buttons: one fetch serves them all for [`KeptGate::FOR`], and who
/// comes while it runs waits for its answer.
pub struct KeptGate<C> {
    env: Env,
    main: PathBuf,
    loaded: Config,
    clock: C,
    kept: Mutex<Option<(Timestamp, Config)>>,
}

impl<C: Clock> KeptGate<C> {
    /// How long a fetch serves: as long as a page waits for the answer about one long list.
    pub const FOR: Duration = Duration::from_secs(60);

    /// The gate of origin/main in `main`, in the place of the one that `loaded` holds.
    pub fn of(env: Env, main: PathBuf, loaded: Config, clock: C) -> KeptGate<C> {
        KeptGate {
            env,
            main,
            loaded,
            clock,
            kept: Mutex::new(None),
        }
    }

    /// The loaded config with that gate. A fetch that failed is tried once more, since another one in the same checkout
    /// makes it fail, and is not kept.
    pub fn config(&self) -> Result<Config, Refusal> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.clock.now();
        if let Some((at, config)) = &*kept
            && now.duration_since(*at).unsigned_abs() < Self::FOR
        {
            return Ok(config.clone());
        }
        let head = MainHead::of(&self.env, &self.main);
        let config = head.gated(&self.loaded).or_else(|_| head.gated(&self.loaded))?;
        *kept = Some((now, config.clone()));
        Ok(config)
    }

    /// Fetches again at the next [`KeptGate::config`], whatever is kept.
    pub fn forget(&self) {
        *self.kept.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}
