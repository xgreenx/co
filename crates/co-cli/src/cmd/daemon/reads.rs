//! Members' reads on the owner's login of GitHub, which the daemon alone holds.

use std::sync::Arc;

use co_command::ghapp::AppConfig;
use co_command::reads::{Answered, Of, OwnersGh, Ran, Read, ReadError, ReadRoute};
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_core::{Build, Clock, CommandRunner, Refusal, TEAM_LEAD};
use co_messages::messages::record::Wake;
use co_messages::msg::notices::WatcherSends;
use co_watch::pace::Budget;
use serde_json::value::RawValue;

use super::installed::Installed;

/// Whose reads a caller without a session counts among.
const NO_SESSION: &str = "the callers without a session";

/// Tells a team lead.
pub trait TellsLead: Send + Sync {
    /// Has one of them hear `text`, which asks nothing.
    fn hears(&self, text: &str) -> Result<(), Refusal>;
}

impl TellsLead for WatcherSends {
    fn hears(&self, text: &str) -> Result<(), Refusal> {
        self.send(TEAM_LEAD, text, true, Wake::Now)?;
        Ok(())
    }
}

/// Runs a read for the installed `co` alone.
pub struct OwnersReads<R, C> {
    /// Who tells a team lead of a member that is past a limit.
    pub lead: Arc<dyn TellsLead>,
    /// What runs them; none for a daemon over a copy of the store.
    pub gh: Option<OwnersGh<R, C>>,
    /// The build whose `app.toml` names the accounts that the App is on, and whose `budget.toml` the limits.
    pub build: Build,
    /// Which callers may read.
    pub installed: Installed,
}

impl<R: CommandRunner, C: Clock> OwnersReads<R, C> {
    /// What gh prints for `read`. A refusal leaves the caller to its own gh, as long as the login is open to that;
    /// [`Answered::Spent`] does not.
    fn read(&self, caller: &Caller, read: &Read) -> Result<Answered, Refusal> {
        let asker = self.installed.asker(caller)?;
        let Some(gh) = &self.gh else {
            return Err(Refusal::new("this daemon reads nothing on the owner's login"));
        };
        let accounts = AppConfig::load(&self.build)?.installations;
        let member = self.installed.identify.asking(caller);
        let member = member.map_or_else(|_| NO_SESSION.to_owned(), |asking| asking.name.to_string());
        // Settings that do not read refuse nobody: co's own limits hold then.
        let limits = Budget::of(&self.build)
            .inspect_err(|error| tracing::warn!(%error, "co daemon: a member's reads go by co's own limits"));
        let limits = limits.unwrap_or_default().reads;
        let answered = gh.read(&member, read, limits, |account| accounts.contains_key(account));
        let whose = match read.whose() {
            Of::Repo(repo) => repo.to_string(),
            Of::Account(account) => account.clone(),
            Of::Nobody => String::new(),
        };
        let words = read.args().join(" ");
        match answered {
            Ok(Ran { shown, lead }) => {
                tracing::info!(%asker, %whose, %words, code = shown.code, "co daemon: a read on the owner's login");
                if let Some(over) = lead {
                    let text = format!(
                        "**The GitHub reads of {member} are past a limit of `budget.toml`,** and go on. They heard: {over}"
                    );
                    if let Err(error) = self.lead.hears(&text) {
                        tracing::warn!(%member, %error, "co daemon: no lead heard of a member past its reads");
                    }
                }
                Ok(Answered::Shown(shown))
            }
            Err(ReadError::AtOnce) => Ok(Answered::Full),
            Err(error) => {
                tracing::warn!(%asker, %whose, %words, %error, "co daemon: a read on the owner's login is refused");
                match error {
                    ReadError::Over(over) => Ok(Answered::Spent(over.to_string())),
                    error => Err(error.into()),
                }
            }
        }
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
