//! Members' reads on the owner's login of GitHub, which the daemon alone holds.

use co_command::ghapp::AppConfig;
use co_command::reads::{Answered, Of, OwnersGh, Read, ReadError, ReadRoute};
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_core::{Build, Clock, Command, CommandRunner, Done, Refusal, RunError};
use co_github::{Counts, Part};
use serde_json::value::RawValue;

use super::installed::Installed;

/// Whom the reads of a caller without a session are counted for.
const NO_SESSION: &str = "without a session";

/// Runs gh, each call counted for the part that asks.
pub struct Counting<R> {
    /// What starts it.
    pub runner: R,
    /// Where the daemon's own calls are counted too.
    pub counts: Counts,
}

impl<R: CommandRunner> CommandRunner for Counting<R> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let done = self.runner.run(command);
        let words = command.argv().iter().skip(1).map(String::as_str);
        let words: Vec<_> = words.filter(|word| !word.starts_with("--")).collect();
        // GitHub takes the question what is left from no limit.
        if words != ["api", "rate_limit"] {
            let said = done.as_ref().map(|done| String::from_utf8_lossy(&done.stderr));
            self.counts.ran(&words, &said.unwrap_or_default());
        }
        done
    }
}

/// Runs a read for the installed `co` alone.
pub struct OwnersReads<R, C> {
    /// What runs them; none for a daemon over a copy of the store.
    pub gh: Option<OwnersGh<R, C>>,
    /// The build whose `app.toml` names the accounts that the App is on.
    pub build: Build,
    /// Which callers may read.
    pub installed: Installed,
}

impl<R: CommandRunner, C: Clock> OwnersReads<R, C> {
    /// What gh prints for `read`. A refusal leaves the caller to its own gh, as long as the login is open to that.
    fn read(&self, caller: &Caller, read: &Read) -> Result<Answered, Refusal> {
        let asker = self.installed.asker(caller)?;
        let Some(gh) = &self.gh else {
            return Err(Refusal::new("this daemon reads nothing on the owner's login"));
        };
        let accounts = AppConfig::load(&self.build)?.installations;
        let member = self.installed.identify.asking(caller);
        let member = member.map_or_else(|_| NO_SESSION.to_owned(), |asking| asking.name.to_string());
        let answered = Part::member(&member).does(|| gh.read(read, |account| accounts.contains_key(account)));
        let whose = match read.whose() {
            Of::Repo(repo) => repo.to_string(),
            Of::Account(account) => account.clone(),
            Of::Nobody => String::new(),
        };
        let words = read.args().join(" ");
        match answered {
            Ok(shown) => {
                tracing::info!(%asker, %whose, %words, code = shown.code, "co daemon: a read on the owner's login");
                Ok(Answered::Shown(shown))
            }
            Err(ReadError::AtOnce) => Ok(Answered::Full),
            Err(error) => {
                tracing::warn!(%asker, %whose, %words, %error, "co daemon: a read on the owner's login is refused");
                Err(error.into())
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
