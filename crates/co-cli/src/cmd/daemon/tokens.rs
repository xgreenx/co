//! The tokens of the company's App, handed out to the members' calls of git and gh.

use std::sync::Arc;

use co_command::ghapp::handed::{ForgetRoute, Handed, Refused, TokenRoute, Wanted};
use co_command::ghapp::{Mint, Scope};
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_core::{Account, Acts, Build, Refusal, Repo};
use serde_json::value::RawValue;

use super::installed::Installed;

/// Hands out a token through the installed `co` alone.
pub struct Tokens {
    /// What mints them.
    pub mint: Arc<dyn Mint + Send + Sync>,
    /// Names who pushes to a repository.
    pub build: Build,
    /// Which callers may have one.
    pub installed: Installed,
}

impl Tokens {
    /// The token `wanted`, or why there is none.
    fn token(&self, caller: &Caller, wanted: &Wanted) -> Result<Handed, Refusal> {
        let asker = self.installed.asker(caller)?;
        // Who asked for what, never the token.
        tracing::info!(%asker, ?wanted, "co daemon: a token of the App is asked for");
        Ok(match wanted {
            Wanted::Repo { repo, scope } => {
                if *scope == Scope::Push && !self.pushes(repo)? {
                    return Ok(Handed::None(format!("the App does not push to {repo}")));
                }
                // The daemon's own acts mint it: a manager's `co run again` or `co run stop`.
                if *scope == Scope::Runs {
                    return Ok(Handed::None(format!(
                        "the App acts on runs of {repo} by a manager's order alone"
                    )));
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
        self.installed.asker(caller)?;
        Ok(self.mint.forget(&refused.repo, &refused.token.0)?)
    }
}

impl Handler for Tokens {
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
