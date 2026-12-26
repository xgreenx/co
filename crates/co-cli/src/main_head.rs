//! origin's main in the main checkout: the pin of a card read now, or of a task opened now.

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{Command, CommandRunner, Config, Env, GitDir, ORIGIN_MAIN, Refusal, Repo, System};
use co_github::{Git, GitReads, MainRow};
use co_page::merges::MergesAlone;
use co_store::origin::{Origin, REWRITES};
use co_store::settings::Settings;

/// How long a fetch of main's head, or a read of it, may take.
const FETCH: Duration = Duration::from_secs(60);

/// How often a fetch of main begins again after another one moved origin/main under it.
const AGAIN: usize = 3;

/// A checkout whose origin/main is fetched.
pub(crate) trait FetchesMain {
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

/// origin's main in the main checkout, read with the real git and gh.
pub struct MainHead<'m> {
    git: Git,
    env: Env,
    main: &'m Path,
}

impl<'m> MainHead<'m> {
    /// origin's main in `main`, read with the real tools `env` finds.
    pub fn of(env: &Env, main: &'m Path) -> MainHead<'m> {
        MainHead {
            git: Git::new(env.real_tool("git", main)),
            env: env.clone().real().for_repo(),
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

    /// The text of the file at `path`, from the checkout's root, in `head`, a commit of origin/main: what the working
    /// tree holds of it does not count.
    pub fn file(&self, head: &str, path: &str) -> Result<String, Refusal> {
        let argv = ["git", "show", &format!("{head}:{path}")].map(String::from);
        let show = Command::new(argv, FETCH).cwd(self.main).env(self.env.clone());
        let unread = |why: &dyn Display| Refusal::new(format!("cannot read {path} in origin/main: {why}"));
        let done = System::default().run(&show).and_then(|done| done.checked());
        let done = done.map_err(|e| unread(&e))?;
        String::from_utf8(done.stdout).map_err(|e| unread(&e))
    }

    /// The files in `folder` of the checkout's root, and in the folders below it, as `head` holds them.
    pub fn files(&self, head: &str, folder: &str) -> Result<Vec<String>, Refusal> {
        let argv = ["git", "ls-tree", "-r", "-z", "--name-only", "--full-tree", head, folder].map(String::from);
        let list = Command::new(argv, FETCH).cwd(self.main).env(self.env.clone());
        let unread = |why: &dyn Display| Refusal::new(format!("cannot list {folder} in origin/main: {why}"));
        let done = System::default().run(&list).and_then(|done| done.checked());
        let names = String::from_utf8(done.map_err(|e| unread(&e))?.stdout).map_err(|e| unread(&e))?;
        Ok(names.split_terminator('\0').map(str::to_owned).collect())
    }

    /// `config` with the merge gate that the newest commit of origin/main holds. Who may merge is what reviewers let
    /// into main: an edit in the main checkout's folder gives no one a merge.
    pub fn gated(&self, config: &Config) -> Result<Config, Refusal> {
        self.gated_at(&self.newest()?, config)
    }

    /// [`MainHead::gated`] at `head`, a commit of origin/main.
    pub(crate) fn gated_at(&self, head: &str, config: &Config) -> Result<Config, Refusal> {
        let approvals = self.file(head, "build/approvals.toml")?;
        let routing = self.file(head, "build/routing.toml")?;
        Ok(config.with_merge_gate(&approvals, &routing)?)
    }

    /// The main branches whose checks `head`, a commit of origin/main, has watched.
    pub(crate) fn mains(&self, head: &str) -> Result<Vec<MainRow>, Refusal> {
        Ok(MainRow::read(&self.file(head, "build/runs.toml")?)?)
    }

    /// The commit origin/main names after a fetch now, from the company's address.
    pub fn newest(&self) -> Result<String, Refusal> {
        let address = MainHead::address(self.main, &self.env)?;
        let argv = [
            "git",
            "fetch",
            "--quiet",
            &address,
            "+refs/heads/main:refs/remotes/origin/main",
        ]
        .map(String::from);
        let fetch = Command::new(argv, FETCH).cwd(self.main).env(self.env.clone());
        self.main
            .fetches_main(|| System::default().run(&fetch).and_then(|done| done.checked()).map(drop))
            .map_err(|e| Refusal::new(format!("cannot fetch origin main: {e}")))?;
        let head = self.git.commit(self.main, ORIGIN_MAIN);
        let head = head.inspect_err(|error| tracing::warn!(%error, "origin/main does not read"));
        head.ok()
            .flatten()
            .map(String::from)
            .ok_or_else(|| Refusal::new("origin/main is unreadable in the main checkout"))
    }
}

impl MainHead<'_> {
    /// The company's address, where the main checkout `main`'s `origin` names the same repository and none of git's
    /// settings sends the address elsewhere, read with the git `env` finds.
    pub(crate) fn address(main: &Path, env: &Env) -> Result<String, Refusal> {
        let told = |args: &[&str]| -> Result<String, Refusal> {
            let git = Command::git(args, FETCH).cwd(main).env(env.clone());
            let done = System::default()
                .run(&git)
                .map_err(|e| Refusal::new(format!("git {}: {e}", args.join(" "))))?;
            Ok(String::from_utf8_lossy(&done.stdout).into_owned())
        };
        let named = told(&["config", "--get", "remote.origin.url"])?;
        let rewrites = told(&["config", "-z", "--get-regexp", REWRITES])?;
        let company = Origin::company(env);
        let address = company.checked(&named)?;
        company.unrewritten(&rewrites)?;
        Ok(address.to_owned())
    }
}

/// The settings that origin/main holds, as the daemon's page reads them.
pub struct MainSettings {
    /// The main checkout.
    pub main: PathBuf,
    /// All but the merge gate, as the daemon took it.
    pub settings: Settings,
}

impl MergesAlone for MainSettings {
    /// They, by the gate in the commit that origin/main names in the checkout: nothing is fetched for a look at the page.
    fn repos(&self) -> Result<Vec<Repo>, Refusal> {
        let main = MainHead::of(&Env::current(), &self.main);
        let config = main.gated_at(&main.pin()?, &self.settings.now().config)?;
        Ok(config.approvals.merge.by_itself().to_vec())
    }
}
