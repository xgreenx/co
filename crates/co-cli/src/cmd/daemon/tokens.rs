//! The tokens of the company's App, handed out to the members' calls of git and gh.

use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;

use co_command::ghapp::handed::{ForgetRoute, Handed, Refused, TokenRoute, Wanted};
use co_command::ghapp::{Mint, Scope};
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_core::{Account, Acts, Build, Refusal, Repo};
use co_messages::answer::{Asking, Identify};
use co_sys::Process;
use serde_json::value::RawValue;

/// Hands a member's session a token through the installed `co` alone.
pub struct Tokens<M> {
    /// What mints, beside the App's key.
    pub mint: M,
    /// Names who pushes to a repository.
    pub build: Build,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
}

impl<M: Mint> Tokens<M> {
    /// The member `caller` asks for, where it runs a program of the daemon's own folder: the one that searches a push
    /// and a text before it asks.
    fn member(&self, caller: &Caller) -> Result<Asking, Refusal> {
        // Read before the walk, which ends with a look at whether the pid is still the caller's.
        let program = Process(caller.pid).file();
        let asking = self.identify.asking(caller)?;
        let folder = |file: Option<PathBuf>| file.as_deref().and_then(Path::parent).map(Path::to_owned);
        let own = folder(Process(process::id().cast_signed()).file());
        match own.is_some() && folder(program) == own {
            true => Ok(asking),
            false => Err(Refusal::new("the App's tokens go to the installed co alone")),
        }
    }

    /// The token `wanted`, or why there is none.
    fn token(&self, caller: &Caller, wanted: &Wanted) -> Result<Handed, Refusal> {
        let asking = self.member(caller)?;
        // Who asked for what, never the token.
        tracing::info!(member = %asking.name, ?wanted, "co daemon: a token of the App is asked for");
        Ok(match wanted {
            Wanted::Repo { repo, scope } => {
                if *scope == Scope::Push && !self.pushes(repo)? {
                    return Ok(Handed::None(format!("the App does not push to {repo}")));
                }
                self.mint.token(repo, *scope).into()
            }
            Wanted::Account { account, age } => self.mint.reading(account, *age).into(),
        })
    }

    /// Whether the App pushes to `repo`.
    fn pushes(&self, repo: &str) -> Result<bool, Refusal> {
        let repo: Repo = repo.parse()?;
        Ok(Acts::installed(&self.build)?.push(&repo) == Account::App)
    }

    fn forget(&self, caller: &Caller, refused: &Refused) -> Result<(), Refusal> {
        self.member(caller)?;
        Ok(self.mint.forget(&refused.repo, &refused.token.0)?)
    }
}

impl<M: Mint + Send + Sync> Handler for Tokens<M> {
    fn routes(&self) -> &'static [&'static str] {
        &[TokenRoute::NAME, ForgetRoute::NAME]
    }

    fn handle(&self, caller: &Caller, route: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        match route {
            ForgetRoute::NAME => ForgetRoute::reply(ask, |refused| self.forget(caller, &refused)),
            _ => TokenRoute::reply(ask, |wanted| self.token(caller, &wanted)),
        }
    }
}
