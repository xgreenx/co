//! The git shim: what is refused of a git call, and the real git run with the rest. git gets the https and file
//! transports, and ssh where a project of the company has its origin by it, so no `ext::` address runs a command, and
//! traces that hide credentials.
//!
//! - A push that skips the search of a clone strangers read is refused, by whichever name it goes.
//! - The company's checkout, its worktrees and the task store share one address and one file of settings: a push from
//!   there reaches the company's repository alone, and no command changes either.

use std::{
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    io,
    iter,
    os::unix::{
        fs::MetadataExt as _,
        process::CommandExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process,
    str,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Env,
    GitDir,
    Refuses,
    RunError,
    System,
    company::{
        BOT_LOGIN,
        CHECKOUT,
        OWNER,
        REPOSITORY,
        remote,
    },
};
use thiserror::Error;

use super::{
    GitSettings,
    call::{
        GitCall,
        Kind,
    },
    ssh::{
        self,
        SshCheck,
    },
};

/// The transports git may use where no project is reached by ssh, as `GIT_ALLOW_PROTOCOL` takes them: it wins over each setting.
const TRANSPORTS: (&str, &str) = ("GIT_ALLOW_PROTOCOL", "https:file");
/// The variable that makes git's traces show credentials.
const SHOWS: &str = "GIT_TRACE_REDACT";
/// How each variable that gives git a setting, or another file of them, begins.
const SETTINGS: &[u8] = b"GIT_CONFIG_";
/// The variable that names a file which `git config` alone reads, in place of those the call's command reads.
const CONFIG_FILE: &str = "GIT_CONFIG";
/// How long git has to tell a setting.
const TIMEOUT: Duration = Duration::from_secs(10);
/// What the App's login ends with, which a name set by hand may lack.
const BOT: &str = "[bot]";

/// Where a clone of the company's repository comes from.
fn ours() -> String {
    match remote() {
        true => format!("https://github.com/{REPOSITORY}"),
        false => format!("~/{CHECKOUT}"),
    }
}

/// Why a git call does not run.
#[derive(Debug, Error)]
pub enum GitShimError {
    /// It may skip the search of a clone strangers read.
    #[error(
        "strangers read this repository, so each push is searched first: run `git push` itself, without `--no-verify` \
         and by no alias. Nothing was sent."
    )]
    Unsearched,
    /// It would change what the checkout, its worktrees and the task store share.
    #[error(
        "`git {command}` would change the settings that the main checkout, each worktree and the task store share. Run \
         it in a clone of your own, `git clone {}` in your work folder. Nothing was changed.",
        ours()
    )]
    Settings {
        /// The command.
        command: String,
    },
    /// It pushes from there past the check of the address.
    #[error(
        "a push from this checkout is checked for its address: run it without `--no-verify`. Nothing was sent."
    )]
    Unchecked,
    /// An alias, or a command that runs no hook, there.
    #[error(
        "`git {command}` may push past the check of the address: run `git push` or the command itself, by no alias. \
         Nothing was run."
    )]
    MayPush {
        /// The command.
        command: String,
    },
    /// The hook that checks the address is not there.
    #[error("the check of a push's address, {}, cannot be found: {source}. Nothing was sent.", hooks.display())]
    NoHook {
        /// The folder it belongs in.
        hooks: PathBuf,
        /// Why not.
        source: io::Error,
    },
    /// git did not answer a question about the call.
    #[error("git does not answer what this call would do: {0}")]
    Asked(#[from] RunError),
    /// One of git's own options, or its program, is no text.
    #[error("`{0}` is no UTF-8 text, so git cannot be asked what this call would do")]
    NoText(String),
    /// What it would push is no commit.
    #[error("git finds no commit by the name {0}, so nothing was sent")]
    NoCommit(String),
    /// The remote did not tell what a ref holds that a forced push replaces.
    #[error("{remote} did not say what {name} holds, so nothing was sent: {said}")]
    NoAnswer {
        /// The remote.
        remote: String,
        /// The ref there.
        name: String,
        /// What git said.
        said: String,
    },
    /// git did not start in place of this process.
    #[error("git: {0}")]
    Start(#[from] io::Error),
}

impl Refuses for GitShimError {}

/// The real git, and where a call of it runs.
#[derive(Clone, Copy, Debug)]
pub struct GitShim<'a> {
    /// The real git.
    pub real: &'a Path,
    /// The environment of the call.
    pub env: &'a Env,
    /// The company's main checkout.
    pub checkout: &'a Path,
    /// The check that git starts in place of ssh; none where no project is reached by it.
    pub ssh: Option<&'a SshCheck>,
}

impl GitShim<'_> {
    /// What of `call` stands on standard error before it runs, though it runs: a commit whose author would be the App.
    pub fn advice(&self, call: &GitCall) -> Result<Option<String>, GitShimError> {
        if call.kind() != Some(Kind::Commit) {
            return Ok(None);
        }
        let Some(bot) = BOT_LOGIN.get() else {
            return Ok(None);
        };
        let author = self.ask(call, &["var", "GIT_AUTHOR_IDENT"])?;
        let app = bot.trim_end_matches(BOT);
        Ok(author.stdout.starts_with(app.as_bytes()).then(|| {
            format!(
                "this commit's author is the App, and commits are {OWNER}'s. Drop the name and email you set (`-c \
                 user.name`, `GIT_AUTHOR_NAME`, or this clone's `git config --unset user.name` and `user.email`), then \
                 `git commit --amend --reset-author --no-edit` before you push."
            )
        }))
    }

    /// `call` as git runs it. It is refused where it may push past the search of a clone strangers read, and in the
    /// company's checkout, a worktree of it or the task store, where it would change what they share or push past the
    /// check of the address. A push from there gets the hook that makes this check, and one from a clone that strangers
    /// read the hook that searches it, whatever the call says of hooks.
    pub fn judged(&self, call: GitCall) -> Result<GitCall, GitShimError> {
        let Some(kind) = call.kind() else {
            return Ok(call);
        };
        // What an alias runs shows in no one place: it may name another one, quote its words, or start a shell, whose git
        // is no shim.
        let hookless =
            kind == Kind::Pusher || kind == Kind::Other && self.is_alias(&call)?;
        // git may take a mistyped command for a push.
        let skips =
            hookless || matches!(kind, Kind::Push | Kind::Other) && call.skips_hooks();
        let search = match skips || kind == Kind::Push {
            true => self.search(&call)?,
            false => None,
        };
        if skips && search.is_some() {
            return Err(GitShimError::Unsearched);
        }
        let command = call
            .command()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let refused = match kind {
            Kind::Push => skips.then_some(GitShimError::Unchecked),
            _ if hookless => Some(GitShimError::MayPush { command }),
            _ if call.writes_settings() => Some(GitShimError::Settings { command }),
            _ => return Ok(call),
        };
        if !self.is_shared(&call)? {
            return Ok(match search {
                Some(hooks) => call.with_hooks(&hooks),
                None => call,
            });
        }
        if let Some(refused) = refused {
            return Err(refused);
        }
        let hooks = self.checkout.join("build/git-hooks/company");
        if let Err(source) = fs::metadata(hooks.join("pre-push")) {
            return Err(GitShimError::NoHook { hooks, source });
        }
        Ok(call.with_hooks(&hooks))
    }

    /// Runs git with `call` in place of this process; returns only why it could not.
    pub fn exec(&self, call: &GitCall) -> GitShimError {
        let mut git = process::Command::new(self.real);
        git.args(call.words()).env_clear().envs(self.env().0);
        GitShimError::Start(git.exec())
    }

    /// What git ends with for `call`, which it runs beside this process for `time` at most.
    pub fn run(&self, time: Duration, call: &GitCall) -> Result<Done, GitShimError> {
        let words: Vec<&str> = call
            .words()
            .skip(call.own().len())
            .map(|word| {
                word.to_str().ok_or_else(|| {
                    GitShimError::NoText(word.to_string_lossy().into_owned())
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(System::default().run(&self.within(time, call, &words)?)?)
    }

    /// The folder of the hook that searches the pushes of the clone `call` runs in; none where nothing searches them. The
    /// clone's files and the settings of a session say it, or else the call and its variables, which never hide what
    /// those say.
    fn search(&self, call: &GitCall) -> Result<Option<PathBuf>, GitShimError> {
        let mut env = self.env.clone();
        env.0
            .retain(|name, _| !name.as_encoded_bytes().starts_with(SETTINGS));
        let session = GitSettings::SESSION.env().into_iter();
        env.0
            .extend(session.map(|(name, value)| (name.into(), value.into())));
        let session = GitShim { env: &env, ..*self };
        for (git, call) in [(&session, &call.placed()), (self, call)] {
            let told =
                git.ask(call, &["config", "--type=path", "--get", "core.hooksPath"])?;
            let hooks = PathBuf::from(String::from_utf8_lossy(&told.stdout).trim_end());
            let hooks = fs::canonicalize(hooks).ok().filter(|_| told.succeeded());
            if let Some(hooks) =
                hooks.filter(|hooks| hooks.ends_with("build/git-hooks/program"))
            {
                return Ok(Some(hooks));
            }
        }
        Ok(None)
    }

    /// Whether the command is an alias, in either way git writes one.
    fn is_alias(&self, call: &GitCall) -> Result<bool, GitShimError> {
        let Some(command) = call.command() else {
            return Ok(false);
        };
        let command = command.to_str().ok_or_else(|| {
            GitShimError::NoText(command.to_string_lossy().into_owned())
        })?;
        for key in [
            format!("alias.{command}"),
            format!("alias.{command}.command"),
        ] {
            if self.ask(call, &["config", "--get", &key])?.succeeded() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether `call` runs in the company's checkout, a worktree of it or the task store.
    fn is_shared(&self, call: &GitCall) -> Result<bool, GitShimError> {
        let common = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        let there = self.ask(call, &common)?;
        let there = str::from_utf8(&there.stdout)
            .ok()
            .map(|folder| Path::new(folder.trim_end_matches('\n')));
        let here = GitDir::shared(self.checkout, &System::default())?;
        let file = |folder: &Path| {
            fs::metadata(folder)
                .ok()
                .map(|folder| (folder.dev(), folder.ino()))
        };
        // A store with a repository of its own has the checkout's address all the same.
        let store = self.checkout.join(".tasks/.git");
        Ok(there.and_then(file).is_some_and(|there| {
            [&here, &store]
                .map(|ours| file(ours))
                .contains(&Some(there))
        }))
    }

    /// The environment git runs with.
    fn env(&self) -> Env {
        let mut env = self.env.clone();
        let (name, mut transports) = TRANSPORTS;
        if let Some(check) = self.ssh {
            transports = ssh::TRANSPORTS;
            check.stands_in(&mut env);
        }
        env.0.insert(name.into(), transports.into());
        env.0.remove(&OsString::from(SHOWS));
        env
    }

    /// What git ends with for `question`, with the options of `call`, on the settings that `call` runs with.
    pub fn ask(&self, call: &GitCall, question: &[&str]) -> Result<Done, GitShimError> {
        Ok(System::default().run(&self.question(call, question)?)?)
    }

    /// `question` to git, with the options of `call`, on the settings that `call` runs with.
    pub fn question(
        &self,
        call: &GitCall,
        question: &[&str],
    ) -> Result<Command<'static>, GitShimError> {
        self.within(TIMEOUT, call, question)
    }

    /// The same, answered within `time`.
    pub(crate) fn within(
        &self,
        time: Duration,
        call: &GitCall,
        question: &[&str],
    ) -> Result<Command<'static>, GitShimError> {
        let mut words = Vec::new();
        for word in iter::once(self.real.as_os_str())
            .chain(call.own().iter().map(OsString::as_os_str))
        {
            let text = word.to_str().ok_or_else(|| {
                GitShimError::NoText(word.to_string_lossy().into_owned())
            })?;
            words.push(text.to_owned());
        }
        words.extend(question.iter().map(|word| (*word).to_owned()));
        let mut env = self.env();
        env.0.remove(OsStr::new(CONFIG_FILE));
        Ok(Command::new(words, time).env(env))
    }
}
