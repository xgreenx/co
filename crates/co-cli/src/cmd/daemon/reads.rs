//! Members' reads on the owner's login of GitHub, which the daemon alone holds: gh's, and those of `co`'s own commands.

use std::sync::Arc;

use co_command::{
    ghapp::AppConfig,
    reads::{
        self,
        Answered,
        Of,
        OwnersGh,
        ReadError,
        ReadRoute,
    },
};
use co_core::{
    Build,
    Clock,
    Command,
    CommandRunner,
    Done,
    Refusal,
    RunError,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
    },
};
use co_github::{
    Counts,
    Gh,
    GitHubReadRoute,
    Part,
    Read,
    TellsCompares,
    Told,
};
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
            let said = done
                .as_ref()
                .map(|done| String::from_utf8_lossy(&done.stderr));
            self.counts.ran(&words, &said.unwrap_or_default());
        }
        done
    }
}

/// The longest answer to a read of `co`'s own, in bytes.
const LONGEST: usize = 16 * 1024 * 1024;

/// Runs a read for the installed `co` alone.
pub struct OwnersReads<R, C> {
    /// What runs them; none for a daemon over a copy of the store.
    pub gh: Option<OwnersGh<R, C>>,
    /// What answers the reads of `co`'s own commands.
    pub github: Gh,
    /// What compares two commits, in copies of the repositories.
    pub compares: Arc<dyn TellsCompares>,
    /// The build whose `app.toml` names the accounts that the App is on.
    pub build: Build,
    /// Which callers may read.
    pub installed: Installed,
}

/// Who asks for a read.
struct Asker<'a, R, C> {
    /// For the log.
    name: String,
    /// Whom its reads are counted for.
    member: String,
    /// What runs them.
    gh: &'a OwnersGh<R, C>,
}

impl<R: CommandRunner, C: Clock> OwnersReads<R, C> {
    /// What gh prints for `read`. A refusal leaves the caller to its own gh, as long as the login is open to that.
    fn gh(&self, caller: &Caller, read: &reads::Read) -> Result<Answered, Refusal> {
        let Asker { name, member, gh } = self.asker(caller)?;
        let accounts = AppConfig::load(&self.build)?.installations;
        let answered = Part::member(&member)
            .does(|| gh.read(read, |account| accounts.contains_key(account)));
        let whose = match read.whose() {
            Of::Repo(repo) => repo.to_string(),
            Of::Account(account) => account.clone(),
            Of::Nobody => String::new(),
        };
        let words = read.args().join(" ");
        match answered {
            Ok(shown) => {
                tracing::info!(asker = %name, %whose, %words, code = shown.code, "co daemon: a read on the owner's login");
                Ok(Answered::Shown(shown))
            }
            Err(ReadError::AtOnce) => Ok(Answered::Full),
            // The caller hears of its own mistake: the log warns of what the daemon could not do.
            Err(error) if error.denied() => {
                tracing::info!(asker = %name, %whose, %words, %error, "co daemon: a read on the owner's login is refused");
                Err(error.into())
            }
            Err(error) => {
                tracing::warn!(asker = %name, %whose, %words, %error, "co daemon: a read on the owner's login failed");
                Err(error.into())
            }
        }
    }

    /// What GitHub answers to `read`, asked anew each time. A refusal leaves the caller to its own client, as long as
    /// the login is open to that.
    fn github(&self, caller: &Caller, read: &Read) -> Result<Told, Refusal> {
        let Asker { name, member, gh } = self.asker(caller)?;
        let accounts = AppConfig::load(&self.build)?.installations;
        let repos = read.repos();
        let installed = |account: &str| accounts.contains_key(account);
        // A copy holds a repository's whole history, so only those of the App's accounts are copied.
        let copies = match read {
            Read::Copied { repo, .. } | Read::CopiedTexts { repo, .. } => {
                Some(repo.owner())
            }
            _ => None,
        };
        let allowed =
            Part::member(&member).does(|| match copies.filter(|&of| !installed(of)) {
                Some(outside) => Err(ReadError::Outside(outside.to_owned())),
                None => gh.allow(&repos, installed),
            });
        let running = match allowed {
            Ok(running) => running,
            Err(ReadError::AtOnce) => return Ok(Told::Full),
            Err(error) if error.denied() => {
                tracing::info!(asker = %name, ?read, %error, "co daemon: a read of co's own is refused");
                return Err(error.into());
            }
            Err(error) => {
                tracing::warn!(asker = %name, ?read, %error, "co daemon: a read of co's own failed");
                return Err(error.into());
            }
        };
        let told = Part::member(&member).goes_on(|| match read {
            Read::Copied { repo, base, head } => {
                let compared = self.compares.compare(repo, (base, head));
                Told::of(compared.map(Arc::unwrap_or_clone))
            }
            Read::CopiedTexts { repo, paths, at } => {
                let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                Told::of(self.compares.texts(repo, at, &paths))
            }
            read => read.of(&self.github),
        });
        drop(running);
        tracing::info!(asker = %name, ?read, whole = matches!(told, Told::Read(_)), "co daemon: a read of co's own");
        match told {
            Told::Read(answer) if answer.get().len() > LONGEST => Ok(Told::TooLong {
                what: "the answer's words".to_owned(),
                bytes: answer.get().len() as u64,
                most: LONGEST as u64,
            }),
            told => Ok(told),
        }
    }

    /// Who `caller` is, and what runs its reads.
    fn asker(&self, caller: &Caller) -> Result<Asker<'_, R, C>, Refusal> {
        let name = self.installed.asker(caller)?;
        let Some(gh) = &self.gh else {
            return Err(Refusal::new(
                "this daemon reads nothing on the owner's login",
            ));
        };
        let member = self.installed.identify.asking(caller);
        let member = member
            .map_or_else(|_| NO_SESSION.to_owned(), |asking| asking.name.to_string());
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

    fn handle(
        &self,
        caller: &Caller,
        route: &str,
        ask: &RawValue,
    ) -> Reply<Box<RawValue>> {
        match route {
            GitHubReadRoute::NAME => {
                GitHubReadRoute::reply(ask, |read| self.github(caller, &read))
            }
            _ => ReadRoute::reply(ask, |read| self.gh(caller, &read)),
        }
    }
}
