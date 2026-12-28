//! origin's main in the main checkout, or the checkout's own in a company without a remote: the pin of a card read now, or
//! of a task opened now.

use std::{
    fmt::Display,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Config,
    Env,
    GitDir,
    Refusal,
    Repo,
    System,
    WATCHER,
    Whole as _,
    company::{
        MAIN,
        main_ref,
    },
};
use co_github::{
    Git,
    GitReads as _,
    MainRow,
};
use co_page::merges::MergesAlone;
use co_store::settings::{
    Settings,
    SettingsSet,
};

use crate::{
    cmd::update::version::Trials,
    git_in::GitIn,
};

/// How long a fetch of main's head, or a read of it, may take.
pub(crate) const FETCH: Duration = Duration::from_secs(60);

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
        if let Some(head) = GitDir::of(self.main).and_then(|git| git.commit(main_ref())) {
            return Ok(head.into());
        }
        if let Ok(Some(head)) = self.git.commit(self.main, main_ref()) {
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
        let show = Command::git(["show", &format!("{head}:{path}")], FETCH)
            .cwd(self.main)
            .env(self.env.clone());
        let unread = |why: &dyn Display| {
            Refusal::new(format!("cannot read {path} in {}: {why}", main_ref()))
        };
        let done = System::default().run(&show).and_then(|done| done.checked());
        let done = done.map_err(|e| unread(&e))?;
        String::from_utf8(done.stdout).map_err(|e| unread(&e))
    }

    /// The files in `folder` of the checkout's root, and in the folders below it, as `head` holds them.
    pub fn files(&self, head: &str, folder: &str) -> Result<Vec<String>, Refusal> {
        let argv = [
            "ls-tree",
            "-r",
            "-z",
            "--name-only",
            "--full-tree",
            head,
            folder,
        ];
        let list = Command::git(argv, FETCH)
            .cwd(self.main)
            .env(self.env.clone());
        let unread = |why: &dyn Display| {
            Refusal::new(format!("cannot list {folder} in {}: {why}", main_ref()))
        };
        let done = System::default().run(&list).and_then(|done| done.checked());
        let names = String::from_utf8(done.map_err(|e| unread(&e))?.stdout)
            .map_err(|e| unread(&e))?;
        Ok(names.split_terminator('\0').map(str::to_owned).collect())
    }

    /// `config` with the merge gate that the newest commit of origin/main holds. Who may merge is what reviewers let
    /// into main: an edit in the main checkout's folder gives no one a merge.
    pub fn gated(&self, config: &Config) -> Result<Config, Refusal> {
        self.gated_at(&self.newest()?, config)
    }

    /// [`MainHead::gated`] at `head`, a commit of origin/main.
    pub(crate) fn gated_at(
        &self,
        head: &str,
        config: &Config,
    ) -> Result<Config, Refusal> {
        let approvals = self.file(head, "build/approvals.toml")?;
        let routing = self.file(head, "build/routing.toml")?;
        Ok(config.with_merge_gate(&approvals, &routing)?)
    }

    /// Whether the daemon brings the versions of co, by `version.toml` in `head`, a commit of origin/main, and so the one
    /// whose request `linked_by` linked.
    pub(crate) fn brings(
        &self,
        head: &str,
        linked_by: Option<&str>,
    ) -> Result<bool, Refusal> {
        if linked_by != Some(WATCHER) {
            return Ok(false);
        }
        Ok(Trials::read(&self.file(head, Trials::FILE)?)?
            .next
            .is_some())
    }

    /// The main branches whose checks `head`, a commit of origin/main, has watched.
    pub(crate) fn mains(&self, head: &str) -> Result<Vec<MainRow>, Refusal> {
        Ok(MainRow::read(&self.file(head, "build/runs.toml")?)?)
    }

    /// The commit origin/main names after a fetch now, from the company's address.
    pub fn newest(&self) -> Result<String, Refusal> {
        let head = GitIn::of(self.main, &self.env).fetched();
        head.map(String::from)
            .map_err(|e| Refusal::new(format!("cannot fetch origin {MAIN}: {e}")))
    }
}

/// The settings that origin/main holds, as the daemon's page reads them.
pub struct MainSettings {
    env: Env,
    /// The main checkout.
    main: PathBuf,
    /// All but the merge gate, as the daemon took it.
    settings: Settings,
    last: Mutex<Option<Alone>>,
}

/// Which repositories merge complete requests by themselves, and what says so.
struct Alone {
    /// The commit of origin/main whose merge gate it is.
    pin: String,
    /// The settings that the gate was read into.
    set: Arc<SettingsSet>,
    repos: Vec<Repo>,
}

impl MainSettings {
    /// Those of the main checkout `main`, read with the tools `env` finds, their merge gate in `settings`.
    pub fn of(env: Env, main: PathBuf, settings: Settings) -> MainSettings {
        MainSettings {
            env,
            main,
            settings,
            last: Mutex::default(),
        }
    }
}

impl MergesAlone for MainSettings {
    /// They, by the gate in the commit that origin/main names in the checkout: nothing is fetched for a look at the page,
    /// and the gate is read once for each commit and each set of settings. One that does not read is read again.
    fn repos(&self) -> Result<Vec<Repo>, Refusal> {
        let head = MainHead::of(&self.env, &self.main);
        let (pin, set) = (head.pin()?, self.settings.now());
        let mut last = self.last.lock().whole();
        if let Some(last) = &*last
            && last.pin == pin
            && Arc::ptr_eq(&last.set, &set)
        {
            return Ok(last.repos.clone());
        }
        let gated = head.gated_at(&pin, &set.config)?;
        let repos = gated.approvals.merge.by_itself().to_vec();
        *last = Some(Alone {
            pin,
            set,
            repos: repos.clone(),
        });
        Ok(repos)
    }
}
