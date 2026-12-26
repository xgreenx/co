//! Members' reads on the owner's login of GitHub, which the daemon alone holds.

use std::sync::Arc;

use co_command::ghapp::{Age, AppConfig, Mint};
use co_command::reads::{Answered, Of, OwnersGh, Read, ReadRoute};
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_core::{Build, Clock, CommandRunner, Refusal};
use serde_json::value::RawValue;

use super::installed::Installed;

/// Whose reads a caller without a session counts among.
const NO_SESSION: &str = "no session";

/// Runs a read for the installed `co` alone.
pub struct OwnersReads<R, C> {
    /// What runs them; none for a daemon over a copy of the store.
    pub gh: Option<OwnersGh<R, C>>,
    /// Tells which accounts the App is on.
    pub mint: Arc<dyn Mint + Send + Sync>,
    /// The build whose `app.toml` names the App.
    pub build: Build,
    /// Which callers may read.
    pub installed: Installed,
}

impl<R: CommandRunner, C: Clock> OwnersReads<R, C> {
    /// What gh prints for `read`. A refusal leaves the caller to its own gh; [`Answered::Not`] is the last word.
    fn read(&self, caller: &Caller, read: &Read) -> Result<Answered, Refusal> {
        let asker = self.installed.asker(caller)?;
        let Some(gh) = self.gh.as_ref().filter(|_| AppConfig::named(&self.build)) else {
            return Err(Refusal::new("this daemon reads nothing on the owner's login"));
        };
        let member = self.installed.identify.asking(caller);
        let member = member.map_or_else(|_| NO_SESSION.to_owned(), |asking| asking.name.to_string());
        let answered = gh.read(&member, read, |account| {
            Ok(self.mint.reads(account, Age::Kept)?.is_some())
        });
        let whose = match read.whose() {
            Of::Repo(repo) => repo.to_string(),
            Of::Account(account) => account.clone(),
            Of::Nobody => String::new(),
        };
        let words = read.args().join(" ");
        Ok(match answered {
            Ok(shown) => {
                tracing::info!(%asker, %whose, %words, code = shown.code, "co daemon: a read on the owner's login");
                Answered::Shown(shown)
            }
            Err(error) => {
                tracing::warn!(%asker, %whose, %words, %error, "co daemon: a read on the owner's login is refused");
                Answered::Not(error.to_string())
            }
        })
    }
}

impl<R, C> Handler for OwnersReads<R, C>
where
    R: CommandRunner + Send + Sync,
    C: Clock + Send + Sync,
{
    fn routes(&self) -> &'static [&'static str] {
        &[ReadRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        ReadRoute::reply(ask, |read| self.read(caller, &read))
    }
}
