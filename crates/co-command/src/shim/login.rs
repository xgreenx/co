//! The login the gh shim runs a call on: the owner's own for a read, a merge or a shell alias, and the App's token for
//! the repository of every other call.

use std::fs::File;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process;

use co_core::Env;

use super::{Expanded, GhCall, MOST_NESTED, Shim, ShimEnv, ShimError};
use crate::ghapp::Mint;

/// Whose login a gh call runs on.
enum Login {
    /// The owner's: a read, a shell alias, or a merge no search asks the repository of.
    Owner,
    /// The App's, or the owner's for a merge.
    Write(Write),
}

/// A gh call that writes.
struct Write {
    /// Whether it merges a pull request, on the owner's login.
    merges: bool,
    /// The extension it runs, by its name.
    extension: Option<String>,
    /// The repository it writes to.
    repo: String,
    /// Its arguments, an alias expanded.
    args: Vec<String>,
}

impl Login {
    /// gh's environment from the shim's own, `env`: with the App's token for the repository, or with none.
    fn env(&self, env: &Env, mint: &impl Mint) -> Result<Env, ShimError> {
        Ok(match self {
            Login::Write(write) if !write.merges => env.clone().for_gh(Some(&mint.token(&write.repo)?)),
            _ => env.clone().for_gh(None),
        })
    }
}

impl Shim<'_> {
    /// The environment the real gh runs `args` with, an alias read as what it runs; refused once the shim runs
    /// [`MOST_NESTED`] deep inside itself.
    ///
    /// Reads and `gh pr merge` run on the owner's login: merges go from the owner's account. A shell alias does too, as
    /// its own gh calls meet the shim. Every other call, an extension's included, gets the App's token for the
    /// repository it names, else the folder's. A call that prints, writes or drops the owner's credential is refused:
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
        let merges = call.merges();
        // A merge needs its repository only where one is searched first.
        if call.reads() || (merges && self.public.is_none()) {
            return Ok(Login::Owner);
        }
        // A `-R` after another flag may be its value, and a merge has no token that holds it to one repository: then
        // the repository gh takes without a `-R` counts, beside those the call may name.
        let without = (merges && call.doubts_repo())
            .then(|| self.env.set("GH_REPO").or_else(|| self.folder_repo().ok()))
            .flatten();
        let repo = match without.or_else(|| call.repo(self.env)) {
            Some(repo) => repo,
            None => self.folder_repo()?,
        };
        Ok(Login::Write(Write {
            merges,
            extension,
            repo,
            args: expanded,
        }))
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
                    _ if !public.takes(&write.repo, call) => input,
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

    /// The repository gh takes a call's from in this folder, asked on the owner's login.
    pub(crate) fn folder_repo(&self) -> Result<String, ShimError> {
        let owner = self.env.clone().for_gh(None);
        let argv = [
            self.real,
            "repo",
            "view",
            "--json",
            "nameWithOwner",
            "--jq",
            ".nameWithOwner",
        ]
        .map(str::to_owned);
        let done = Shim { env: &owner, ..*self }.run(argv, Some(self.cwd))?.checked()?;
        let repo = String::from_utf8_lossy(&done.stdout).trim().to_lowercase();
        if repo.is_empty() {
            return Err(ShimError::NoFolderRepo(self.cwd.to_owned()));
        }
        Ok(repo)
    }
}
