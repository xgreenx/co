//! The login the gh shim runs a call on. A write has the login acts.toml names for it: the App's token for its
//! repository, or the owner's own. A read the App sees whole has its reading token, where it is installed; every other
//! read and a shell alias run on the owner's own.

use std::{
    fs::File,
    io::Read,
    os::unix::process::CommandExt,
    process,
};

use co_core::{
    Account,
    Acts,
    Doer,
    Env,
    Kind,
    Repo,
};
use co_github::LoginFile as _;

use super::{
    Expanded,
    GhCall,
    MOST_NESTED,
    Shim,
    ShimEnv,
    ShimError,
    gh::Doing,
};
use crate::{
    ghapp::{
        Age,
        Elsewhere,
        Mint,
        Scope,
    },
    reads::{
        NoRead,
        Read as OwnersRead,
    },
};

/// What GraphQL calls the merge of a pull request, now or once it can, and of a branch without one.
const MERGES: [&str; 4] = [
    "mergePullRequest",
    "enablePullRequestAutoMerge",
    "enqueuePullRequest",
    "mergeBranch",
];

/// Whose login a gh call runs on.
enum Login {
    /// The owner's: a read, or a shell alias.
    Owner,
    /// The App's reading token of that age for this account, or the owner's login where it gives none. Where that login is
    /// closed, a token of another account reads what everybody may.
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
    /// What its token has to allow: an extension's calls are not known.
    fn scope(&self) -> Result<Scope, ShimError> {
        Ok(match self.extension {
            Some(_) => Scope::Everything,
            None => GhCall::of(&self.args)?.scope(),
        })
    }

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
            Login::Write(write) if write.account == Account::App => env
                .clone()
                .for_gh(Some(&mint.token(&write.repo, write.scope()?)?)),
            Login::Read(account, age) => {
                let elsewhere = match env.login_closed() {
                    true => Elsewhere::Public,
                    false => Elsewhere::Nothing,
                };
                let token = mint.reads(account, *age, elsewhere).ok().flatten();
                env.clone().for_gh(token.as_deref())
            }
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
    /// The login `args` run on, an alias read as what it runs, and for a write its arguments and its repository; refused
    /// once the shim runs [`MOST_NESTED`] deep inside itself.
    ///
    /// A read the App sees whole gets its reading token, where it is installed on the repository's account. Every other
    /// read runs on the owner's login, and with that token too where the login is closed to this process: on an account
    /// where the App is not installed, with that of another one. A shell alias does too, as its own gh calls meet the
    /// shim. Every other call, an extension's included, writes: it runs on the login acts.toml names for it, and where
    /// that is the App's it gets the token for the repository it names, else the folder's. A merge a program does is
    /// refused. A call that prints, writes or drops the owner's credential is refused: a `gh auth` form but
    /// `gh auth status` without a token flag, and a `gh config` call but `list` and `get` of a key gh documents, which
    /// refuses a host's `oauth_token` wherever `-h` stands and every `set`. So is a call with a flag before its verb, but
    /// for those [`GhCall::of`] takes there.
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
            let app = (call.app_reads() || self.env.login_closed())
                .then(|| self.app_account(call));
            return Ok(app
                .flatten()
                .map_or(Login::Owner, |account| Login::Read(account, age)));
        }
        // A `-R` after another flag may be its value, and a merge on the owner's login has no token that holds it to
        // one repository: then the repository gh takes without a `-R` counts, beside those the call may name.
        let without = (call.merges() && call.doubts_repo())
            .then(|| self.env.set("GH_REPO").or_else(|| self.folder_repo().ok()))
            .flatten();
        let repo = match call.merges_in().or(without).or_else(|| call.repo(self.env)) {
            Some(repo) => repo,
            None => self.folder_repo()?,
        };
        // By its plain name, which the App's token is asked by.
        let repo = GhCall::named(&repo).map_or(repo, String::from);
        self.leaves_it_to_co(call, &repo)?;
        Ok(Login::Write(Write {
            account: self.account(call, &repo)?,
            extension,
            repo,
            args: expanded,
        }))
    }

    /// The read of `args` that runs on the owner's login, or why the daemon runs none such; None for every other call.
    pub fn owners_read(
        &self,
        args: &[String],
    ) -> Result<Option<Result<OwnersRead, NoRead>>, ShimError> {
        let Expanded::Args(args) = self.expand_gh(args)? else {
            return Ok(None);
        };
        let call = GhCall::of(&args)?;
        let shows = call.command().is_some()
            && call.reads()
            && !args.iter().any(|arg| arg == "--help");
        let apps = call.app_reads() && self.app_account(call).is_some();
        if !shows || apps || call.credential_form().is_some() {
            return Ok(None);
        }
        Ok(Some(OwnersRead::of(&args, self)))
    }

    /// Refuses `call`, a write to `repo`, where it merges and `co` alone merges in a repository that it may name.
    fn leaves_it_to_co(&self, call: GhCall<'_>, repo: &str) -> Result<(), ShimError> {
        let route = call.merge_route();
        let merges = route.is_some() || call.doing() == Some(Doing::Act(Kind::Merge));
        if !merges || call.stops_auto_merge() {
            return Ok(());
        }
        let acts = self
            .acts
            .as_ref()
            .map_err(|why| ShimError::Acts(why.to_string()))?;
        // One that gh fills in, or that is a number, may be any of them.
        let untold = route.is_some_and(|route| route.parse::<Repo>().is_err());
        let named = call.may_name();
        let mut only = acts.only_co_merges().iter();
        let held = only.find(|only| {
            untold
                || only.named_in(repo)
                || named.iter().any(|named| only.named_in(named))
        });
        held.map_or(Ok(()), |only| Err(ShimError::OnlyCo(only.clone())))
    }

    /// Refuses `write`, whose `call` is one of GraphQL, where it sends a merge and its login reaches a repository in
    /// which `co` alone merges: the call names a pull request by an id that tells no repository.
    fn sends_no_merge(
        &self,
        write: &Write,
        call: GhCall<'_>,
        input: Option<File>,
        stdin: &mut impl Read,
    ) -> Result<Option<File>, ShimError> {
        let acts = self
            .acts
            .as_ref()
            .map_err(|why| ShimError::Acts(why.to_string()))?;
        // The App's token opens one repository, the owner's login each.
        let mut only = acts.only_co_merges().iter();
        let held = only
            .find(|only| write.account == Account::Owner || only.named_in(&write.repo));
        let Some(only) = held.filter(|_| call.graphql()) else {
            return Ok(input);
        };
        let (sent, input) = self.sent(call, input, stdin)?;
        let sent = String::from_utf8_lossy(&sent);
        match MERGES.iter().any(|merge| sent.contains(merge)) {
            true => Err(ShimError::OnlyCo(only.clone())),
            false => Ok(input),
        }
    }

    /// The account `call`, a write to `repo`, runs on. The owner's login reaches every repository, so it is taken only
    /// where each one the call may name has it; the App's token opens `repo` alone.
    fn account(&self, call: GhCall<'_>, repo: &str) -> Result<Account, ShimError> {
        let acts = self
            .acts
            .as_ref()
            .map_err(|why| ShimError::Acts(why.to_string()))?;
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

    /// The account a read is of; none where neither the call nor git's remotes here name one: to ask gh would cost the
    /// call the App's token saves.
    fn app_account(&self, call: GhCall<'_>) -> Option<String> {
        if let Some(owner) = call.searches() {
            return Some(owner.to_owned());
        }
        let named = call.read_repo().or_else(|| call.repo(self.env));
        let repo = named.or_else(|| Some(self.remotes_repo()?.to_string()))?;
        repo.split_once('/').map(|(account, _)| account.to_owned())
    }

    /// The real gh with `args`, the environment of their login and `input`, when given, as its standard input. A write
    /// to a repository strangers read is searched first, its standard input read from
    /// `stdin` unless `input` holds it.
    pub fn gh(
        &self,
        args: &[String],
        input: Option<File>,
        stdin: &mut impl Read,
        mint: &impl Mint,
    ) -> Result<process::Command, ShimError> {
        let login = self.login(args)?;
        let input = match &login {
            Login::Write(write) => {
                self.sends_no_merge(write, GhCall::of(&write.args)?, input, stdin)?
            }
            Login::Owner | Login::Read(..) => input,
        };
        let input = match (&login, self.public) {
            (Login::Write(write), Some(public)) => {
                let call = GhCall::of(&write.args)?;
                match &write.extension {
                    _ if !public.takes(&write.repo, call)
                        && !write.reaches_unread(call) =>
                    {
                        input
                    }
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
    pub fn exec_gh(
        &self,
        args: &[String],
        input: Option<File>,
        stdin: &mut impl Read,
        mint: &impl Mint,
    ) -> ShimError {
        match self.gh(args, input, stdin, mint) {
            Ok(mut gh) => ShimError::Io(gh.exec()),
            Err(e) => e,
        }
    }
}
