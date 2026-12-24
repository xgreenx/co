//! The login the gh shim runs a call on. A write has the login acts.toml names for it: the App's token for its
//! repository, or the owner's own. A read the App sees whole has its reading token, where it is installed; every other
//! read and a shell alias run on the owner's own.

use std::fs::File;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process;

use co_core::{Account, Acts, Doer, Env, Repo};

use super::gh::Doing;
use super::{Expanded, GhCall, MOST_NESTED, Shim, ShimEnv, ShimError};
use crate::ghapp::{Age, Mint};

/// Whose login a gh call runs on.
enum Login {
    /// The owner's: a read, or a shell alias.
    Owner,
    /// The App's reading token of that age for this account, or the owner's login where it gives none.
    Read(String, Age),
    /// That of the write's account.
    Write(Write),
}

/// A gh call that writes.
struct Write {
    /// The account it runs on.
    account: Account,
    /// The extension it runs, by its name.
    extension: Option<String>,
    /// The repository it writes to.
    repo: String,
    /// Its arguments, an alias expanded.
    args: Vec<String>,
}

impl Write {
    /// Whether `call`, this write, may reach a repository nobody read in its words: an address of a form that is not
    /// known, on a login that opens more than one.
    fn reaches_unread(&self, call: GhCall<'_>) -> bool {
        self.account == Account::Owner && call.strange_links().next().is_some()
    }
}

impl Login {
    /// gh's environment from the shim's own, `env`: with the App's token for the repository, or with none.
    fn env(&self, env: &Env, mint: &impl Mint) -> Result<Env, ShimError> {
        Ok(match self {
            Login::Write(write) if write.account == Account::App => env.clone().for_gh(Some(&mint.token(&write.repo)?)),
            Login::Read(account, age) => env.clone().for_gh(mint.reads(account, *age).as_deref()),
            _ => env.clone().for_gh(None),
        })
    }
}

impl Doing {
    /// Whose account a member does it on in `repo`; refused where a program does it.
    fn account(self, acts: &Acts, repo: &Repo) -> Result<Account, ShimError> {
        match self {
            Doing::Comment => Ok(acts.comment(repo)),
            Doing::Act(kind) => match acts.of_member(kind, repo) {
                Doer::Account(account) => Ok(*account),
                Doer::Program { .. } => Err(ShimError::Program(repo.clone())),
            },
        }
    }
}

impl Shim<'_> {
    /// The environment the real gh runs `args` with, an alias read as what it runs; refused once the shim runs
    /// [`MOST_NESTED`] deep inside itself.
    ///
    /// A read the App sees whole gets its reading token, where it is installed on the repository's account. Every other
    /// read runs on the owner's login. A shell alias does too, as its own gh calls meet the shim. Every other call, an
    /// extension's included, writes: it runs on the login acts.toml names for it, and where that is the App's it gets
    /// the token for the repository it names, else the folder's. A merge a program does is refused. A call that prints, writes or drops the owner's credential is refused:
    /// a `gh auth` form but `gh auth status` without a token flag, and a `gh config` call but `list` and `get` of a
    /// key gh documents, which refuses a host's `oauth_token` wherever `-h` stands and every `set`. So is a call with a flag before
    /// its verb, but for those [`GhCall::of`] takes there.
    pub fn gh_env(&self, args: &[String], mint: &impl Mint) -> Result<Env, ShimError> {
        self.login(args)?.env(self.env, mint)
    }

    /// The login `args` run on, and for a write its arguments and its repository.
    fn login(&self, args: &[String]) -> Result<Login, ShimError> {
        let nested = self.env.nested();
        if nested >= MOST_NESTED {
            return Err(ShimError::Nested {
                real: self.real.to_owned(),
                nested,
            });
        }
        let (expanded, extension) = match self.expand_gh(args)? {
            Expanded::Args(expanded) => (expanded, None),
            Expanded::Shell => return Ok(Login::Owner),
            Expanded::Extension(name) => (args.to_vec(), Some(name)),
        };
        let call = GhCall::of(&expanded)?;
        if let Some(refused) = call.credential_form() {
            return Err(ShimError::Credential(refused));
        }
        if call.reads() {
            let age = if call.watches() { Age::New } else { Age::Kept };
            return Ok(self
                .app_account(call)
                .map_or(Login::Owner, |account| Login::Read(account, age)));
        }
        // A `-R` after another flag may be its value, and a merge on the owner's login has no token that holds it to one
        // repository: then the repository gh takes without a `-R` counts, beside those the call may name.
        let without = (call.merges() && call.doubts_repo())
            .then(|| self.env.set("GH_REPO").or_else(|| self.folder_repo().ok()))
            .flatten();
        let repo = match call.merges_in().or(without).or_else(|| call.repo(self.env)) {
            Some(repo) => repo,
            None => self.folder_repo()?,
        };
        // By its plain name, which the App's token is asked by.
        let repo = GhCall::named(&repo).map_or(repo, String::from);
        Ok(Login::Write(Write {
            account: self.account(call, &repo)?,
            extension,
            repo,
            args: expanded,
        }))
    }

    /// The account `call`, a write to `repo`, runs on. The owner's login reaches every repository, so it is taken only
    /// where each one the call may name has it; the App's token opens `repo` alone.
    fn account(&self, call: GhCall<'_>, repo: &str) -> Result<Account, ShimError> {
        let acts = self.acts.as_ref().map_err(|why| ShimError::Acts(why.to_string()))?;
        let Some(doing) = call.doing() else {
            return Ok(acts.others());
        };
        let of = |text: &str| match GhCall::named(text) {
            Some(repo) => doing.account(acts, &repo),
            None => Ok(acts.others()),
        };
        if of(repo)? == Account::App {
            return Ok(Account::App);
        }
        // What holds no `/` is no repository to gh either.
        for named in call.may_name().iter().filter(|named| named.contains('/')) {
            if of(named)? == Account::App {
                return Ok(Account::App);
            }
        }
        if acts.others() == Account::App && !call.merges() && call.doubts_repo() {
            let folder = self.env.set("GH_REPO").or_else(|| self.folder_repo().ok());
            return folder.map_or(Ok(Account::App), |folder| of(&folder));
        }
        Ok(Account::Owner)
    }

    /// The account a read the App sees whole is of; none where neither the call nor git's remotes here name one: to
    /// ask gh would cost the call the App's token saves.
    fn app_account(&self, call: GhCall<'_>) -> Option<String> {
        if !call.app_reads() {
            return None;
        }
        let named = call.read_repo().or_else(|| call.repo(self.env));
        let repo = named.or_else(|| Some(self.remotes_repo()?.to_string()))?;
        repo.split_once('/').map(|(account, _)| account.to_owned())
    }

    /// The real gh with `args`, [`Shim::gh_env`]'s environment and `input`, when given, as its standard input. A write
    /// to the repository strangers read is searched first, its standard input read from
    /// `stdin` unless `input` holds it.
    pub fn gh(
        &self,
        args: &[String],
        input: Option<File>,
        stdin: &mut impl Read,
        mint: &impl Mint,
    ) -> Result<process::Command, ShimError> {
        let login = self.login(args)?;
        let input = match (&login, self.public) {
            (Login::Write(write), Some(public)) => {
                let call = GhCall::of(&write.args)?;
                match &write.extension {
                    _ if !public.takes(&write.repo, call) && !write.reaches_unread(call) => input,
                    Some(name) => return Err(ShimError::Extension(name.clone())),
                    None => self.screen(public, call, input, stdin)?,
                }
            }
            _ => input,
        };
        let env = login.env(self.env, mint)?;
        let mut gh = process::Command::new(self.real);
        gh.args(args).current_dir(self.cwd).env_clear().envs(env.0);
        if let Some(input) = input {
            gh.stdin(input);
        }
        Ok(gh)
    }

    /// Runs [`Shim::gh`] in place of this process; returns only why it could not.
    pub fn exec_gh(&self, args: &[String], input: Option<File>, stdin: &mut impl Read, mint: &impl Mint) -> ShimError {
        match self.gh(args, input, stdin, mint) {
            Ok(mut gh) => ShimError::Io(gh.exec()),
            Err(e) => e,
        }
    }
}
