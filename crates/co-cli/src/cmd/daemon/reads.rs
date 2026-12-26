//! Members' reads on the owner's login of GitHub, which the daemon alone holds: gh's, and those of `co`'s own commands.

use std::sync::Arc;

use co_command::ghapp::AppConfig;
use co_command::reads::{self, Answered, Of, OwnersGh, Ran, ReadError, ReadRoute};
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_core::{Build, Clock, CommandRunner, Refusal, TEAM_LEAD};
use co_github::{Gh, GitHubReadRoute, Read, Told};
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

/// The longest answer to a read of `co`'s own, in bytes.
const LONGEST: usize = 16 * 1024 * 1024;

/// Runs a read for the installed `co` alone.
pub struct OwnersReads<R, C> {
    /// Who tells a team lead of a member that is past a limit.
    pub lead: Arc<dyn TellsLead>,
    /// What runs them; none for a daemon over a copy of the store.
    pub gh: Option<OwnersGh<R, C>>,
    /// What answers the reads of `co`'s own commands.
    pub github: Gh,
    /// The build whose `app.toml` names the accounts that the App is on, and whose `budget.toml` the limits.
    pub build: Build,
    /// Which callers may read.
    pub installed: Installed,
}

/// Who asks for a read.
struct Asker<'a, R, C> {
    /// For the log.
    name: String,
    /// Whose reads it counts among.
    member: String,
    /// What runs them.
    gh: &'a OwnersGh<R, C>,
}

impl<R: CommandRunner, C: Clock> OwnersReads<R, C> {
    /// What gh prints for `read`. A refusal leaves the caller to its own gh, as long as the login is open to that;
    /// [`Answered::Spent`] does not.
    fn gh(&self, caller: &Caller, read: &reads::Read) -> Result<Answered, Refusal> {
        let Asker { name, member, gh } = self.asker(caller)?;
        let accounts = AppConfig::load(&self.build)?.installations;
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
                tracing::info!(asker = %name, %whose, %words, code = shown.code, "co daemon: a read on the owner's login");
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
                tracing::warn!(asker = %name, %whose, %words, %error, "co daemon: a read on the owner's login is refused");
                match error {
                    ReadError::Over(over) => Ok(Answered::Spent(over.to_string())),
                    error => Err(error.into()),
                }
            }
        }
    }

    /// What GitHub answers to `read`, asked anew each time. A refusal leaves the caller to its own client, as long as
    /// the login is open to that.
    fn github(&self, caller: &Caller, read: &Read) -> Result<Told, Refusal> {
        let Asker { name, member, gh } = self.asker(caller)?;
        let accounts = AppConfig::load(&self.build)?.installations;
        let repos = read.repos();
        let allowed = gh.allow(&member, &repos, |account| accounts.contains_key(account));
        let running = match allowed {
            Ok(running) => running,
            Err(ReadError::AtOnce) => return Ok(Told::Full),
            Err(error) => {
                tracing::warn!(asker = %name, ?read, %error, "co daemon: a read of co's own is refused");
                return Err(error.into());
            }
        };
        let told = read.of(&self.github);
        drop(running);
        tracing::info!(asker = %name, ?read, whole = matches!(told, Told::Read(_)), "co daemon: a read of co's own");
        match told {
            Told::Read(answer) if answer.get().len() > LONGEST => Err(Refusal::new(format!(
                "the answer is longer than the {LONGEST} bytes the daemon gives"
            ))),
            told => Ok(told),
        }
    }

    /// Who `caller` is, and what runs its reads.
    fn asker(&self, caller: &Caller) -> Result<Asker<'_, R, C>, Refusal> {
        let name = self.installed.asker(caller)?;
        let Some(gh) = &self.gh else {
            return Err(Refusal::new("this daemon reads nothing on the owner's login"));
        };
        let member = self.installed.identify.asking(caller);
        let member = member.map_or_else(|_| NO_SESSION.to_owned(), |asking| asking.name.to_string());
        Ok(Asker { name, member, gh })
    }
}

impl<R, C> Handler for OwnersReads<R, C>
where
    R: CommandRunner + Send + Sync,
    C: Clock + Send + Sync,
{
    fn routes(&self) -> &'static [&'static str] {
        &[ReadRoute::NAME, GitHubReadRoute::NAME]
    }

    fn handle(&self, caller: &Caller, route: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        match route {
            GitHubReadRoute::NAME => GitHubReadRoute::reply(ask, |read| self.github(caller, &read)),
            _ => ReadRoute::reply(ask, |read| self.gh(caller, &read)),
        }
    }
}
