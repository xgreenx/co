//! Runs the Kimi, Codex and Antigravity CLIs as company members. Each vendor's adapter tells the launcher which
//! process carries one summon, on a new conversation or the member's last, and what each line of its output means.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

pub mod antigravity;
pub mod codex;
pub mod config;
pub mod kimi;
pub mod program;
pub mod usage;

use std::{
    collections::BTreeMap,
    error::Error as StdError,
    fmt,
    io,
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    time::Duration,
};

use co_core::{
    CliTokens,
    Done,
    MemberName,
    RunError,
};
use jiff::Timestamp;
use program::Program;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;
use usage::{
    NoUsage,
    ReadUsage,
};

/// A vendor CLI a member runs in: `harness` in the member's hire, and `[launcher.adapter.<vendor>]` in
/// `build/harness.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub enum Vendor {
    /// Google's Antigravity CLI, `agy`.
    Antigravity,
    /// OpenAI's Codex CLI.
    Codex,
    /// Moonshot's Kimi Code CLI.
    Kimi,
}

impl Vendor {
    /// Every vendor, by name.
    pub const ALL: [Vendor; 3] = [Vendor::Antigravity, Vendor::Codex, Vendor::Kimi];

    /// The vendor's name, as a hire and `build/harness.toml` spell it.
    pub fn name(self) -> &'static str {
        match self {
            Vendor::Antigravity => "antigravity",
            Vendor::Codex => "codex",
            Vendor::Kimi => "kimi",
        }
    }

    /// The plan the CLI signs in to, as the program that reads the plans' limits names it.
    pub fn plan(self) -> &'static str {
        match self {
            Vendor::Antigravity => "Google",
            Vendor::Codex => "ChatGPT",
            Vendor::Kimi => "Kimi",
        }
    }

    /// Whether this CLI serves on this machine. The one place that says which CLIs do.
    pub fn serves(self) -> bool {
        match self {
            Vendor::Antigravity => true,
            Vendor::Codex | Vendor::Kimi => false,
        }
    }

    /// Whether the CLI starts with `service`, its `[launcher.adapter.<vendor>.service]` table: one that serves on this machine
    /// needs each value there, and for any other the table would be read and then ignored.
    pub fn check_service(self, service: Option<&Guarding>) -> Result<(), AdapterError> {
        match (self.serves(), service) {
            (true, Some(service)) if service.stands() => Ok(()),
            (true, _) => Err(AdapterError::Service { vendor: self }),
            (false, None) => Ok(()),
            (false, Some(_)) => Err(AdapterError::NoService { vendor: self }),
        }
    }

    /// The words that each start of its program begins with, whatever it is for.
    fn standing(self) -> Vec<String> {
        match self {
            Vendor::Codex => codex::standing(),
            Vendor::Antigravity | Vendor::Kimi => Vec::new(),
        }
    }

    /// How long a CLI's sign-in status command may run.
    const STATUS_WITHIN: Duration = Duration::from_secs(30);

    /// The adapter that runs the CLI `install` names.
    pub fn adapter(self, install: Install) -> Result<Box<dyn Adapter>, AdapterError> {
        self.check_service(install.guard.as_ref())?;
        match self {
            Vendor::Antigravity => antigravity::adapter(install),
            Vendor::Codex => codex::adapter(install),
            Vendor::Kimi => kimi::adapter(install),
        }
    }

    /// Runs `program` with `args` and `env` to check sign-in: [`AdapterError::SignIn`] with `missing`'s reason when it
    /// flags a missing sign-in, [`AdapterError::Run`] when the command failed to run or exited non-zero otherwise.
    pub(crate) fn check_sign_in(
        self,
        (program, args): (&Program, &[String]),
        env: &[(&'static str, String)],
        missing: impl FnOnce(&Done) -> Option<String>,
    ) -> Result<(), AdapterError> {
        let ran = |source| AdapterError::Run {
            vendor: self,
            source,
        };
        let start = program.start(self, args, env)?;
        let done = program.answers(start, Self::STATUS_WITHIN).map_err(ran)?;
        if let Some(why) = missing(&done) {
            return Err(AdapterError::SignIn { vendor: self, why });
        }
        done.checked().map(drop).map_err(ran)
    }
}

impl fmt::Display for Vendor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A harness name no adapter runs.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("no adapter runs the harness {0:?}: it is one of antigravity, codex or kimi")]
pub struct UnknownVendor(pub String);

impl FromStr for Vendor {
    type Err = UnknownVendor;

    fn from_str(name: &str) -> Result<Vendor, UnknownVendor> {
        Vendor::ALL
            .into_iter()
            .find(|vendor| vendor.name() == name)
            .ok_or_else(|| UnknownVendor(name.to_owned()))
    }
}

co_core::from_text!(Vendor);

/// Where a vendor's CLI sits and what it runs, from `[launcher.adapter.<vendor>]`, and the launcher's own folder.
#[derive(Clone, Debug)]
pub struct Install {
    /// The CLI.
    pub program: Program,
    /// The model id the CLI runs, as the vendor names it.
    pub model: String,
    /// The launcher's folder, `~/.cache/co-harness/<member>`: what the launcher keeps for the CLI, such as a sign-in
    /// it refreshes.
    pub folder: PathBuf,
    /// The settings for a CLI that serves on this machine, from its table; none for one that serves nowhere.
    pub guard: Option<Guarding>,
}

/// What the launcher needs for a CLI that serves on this machine, from the CLI's settings. A command starts without
/// the CLI's own variables, which a startup file clears, and at each turn the launcher checks that the CLI's local
/// service refuses a call that carries no token. Every value comes from the settings, not from code: it is the table
/// `[launcher.adapter.<vendor>.service]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Guarding {
    /// The line written into the shell's startup file that clears the CLI's own variables from each command.
    pub clear: String,
    /// How many ports the CLI opens, each of which the check asks.
    pub ports: usize,
    /// The request each port is asked, without a token.
    #[serde(flatten)]
    pub ask: Ask,
}

/// The request that a port of the CLI's service is asked with no token.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Ask {
    /// Its path, the table's `ask`.
    #[serde(rename = "ask")]
    pub path: String,
    /// Its body.
    #[serde(default)]
    pub body: String,
    /// The extra headers it carries, by name; none where the table leaves them out.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

impl Guarding {
    /// Whether every value stands: an empty one is as good as missing, so the CLI does not start.
    fn stands(&self) -> bool {
        self.ports > 0 && !self.clear.is_empty() && !self.ask.path.is_empty()
    }
}

impl Install {
    /// Refuses an install of `vendor` whose executable is no file.
    pub(crate) fn stands(&self, vendor: Vendor) -> Result<(), AdapterError> {
        match self.program.path().is_file() {
            true => Ok(()),
            false => Err(AdapterError::Missing {
                vendor,
                path: self.program.path().to_owned(),
            }),
        }
    }
}

/// What the member reads first: its role, its name, and its role card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// The member's role, such as `red-team`.
    pub role: String,
    /// The member's name.
    pub name: MemberName,
    /// The role card's text.
    pub text: String,
}

/// A conversation a CLI keeps and resumes by its id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Conversation(pub String);

impl fmt::Display for Conversation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A file written under the CLI's home: its settings and the member's card before each summon, or what stands before every
/// start of its [`Program`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// Its path under the home.
    pub path: PathBuf,
    /// Its text.
    pub text: String,
}

/// How a turn ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It ended as the member finished it.
    Done,
    /// It failed: the CLI's error.
    Failed(String),
    /// The plan's usage limit refused it, until `refresh` when the answer named a time.
    Limited {
        /// The CLI's error.
        error: String,
        /// When the limit lifts.
        refresh: Option<Timestamp>,
    },
}

/// What carries one summon: the arguments of the CLI, and the bytes its stdin reads before it is closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    /// The CLI's arguments.
    pub args: Vec<String>,
    /// What its stdin reads.
    pub stdin: Vec<u8>,
}

/// The stream of the CLI a line came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Its standard output.
    Stdout,
    /// Its standard error, which the launcher also copies to its log.
    Stderr,
}

/// What one line of the CLI's output means to the launcher.
#[derive(Debug)]
pub enum Heard {
    /// The CLI named its conversation: the launcher keeps it, and the next summon resumes it.
    Started(Conversation),
    /// The conversation the summon resumed is gone: the launcher forgets it, and the next summon, at once, starts a
    /// new one.
    Lost,
    /// The turn ended.
    Ended(Ended),
    /// The turn ended as the member finished it, and the CLI named its conversation only then: the launcher keeps
    /// it, as for [`Heard::Started`].
    Finished(Conversation),
    /// The CLI says that it holds no sign-in. It can say so of one that stands, when its check ran out of time: the
    /// launcher asks [`Adapter::signed_in`].
    SignedOut,
    /// A line the adapter cannot read, for the launcher's log.
    Unread(String),
}

impl Heard {
    /// A line that no event of the CLI reads as; none for a blank one.
    pub(crate) fn unread(line: &str) -> Option<Heard> {
        (!line.trim().is_empty()).then(|| Heard::Unread(line.to_owned()))
    }
}

/// Tokens one line of the CLI's output counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    /// One model call's.
    Call(CliTokens),
    /// The whole conversation's so far, earlier turns included.
    Conversation(CliTokens),
}

/// Why an adapter cannot do what the launcher asks.
#[derive(Debug, Error)]
pub enum AdapterError {
    /// The CLI's sign-in does not let it run: the owner signs the member in again.
    #[error("{vendor}'s sign-in {why}")]
    SignIn {
        /// The vendor.
        vendor: Vendor,
        /// What the sign-in lacks.
        why: String,
    },
    /// The CLI is not the version its adapter speaks: a person installs that one.
    #[error("{vendor} reports {found}, and its adapter was tried with {wanted} alone")]
    Version {
        /// The vendor.
        vendor: Vendor,
        /// The version the CLI reports.
        found: String,
        /// The version to install.
        wanted: &'static str,
    },
    /// A file the CLI needs is missing.
    #[error("{vendor} needs {path}, which is missing")]
    Missing {
        /// The vendor.
        vendor: Vendor,
        /// The missing file.
        path: PathBuf,
    },
    /// The member's agent file cannot be written for its role.
    #[error("no agent file for the role {role:?}: {why}")]
    AgentFile {
        /// The member's role.
        role: String,
        /// Why.
        why: String,
    },
    /// A file of the CLI's home did not read, or the home was not kept.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The CLI's report of its plan's usage did not read.
    #[error("{vendor}'s usage read failed: {why}")]
    Usage {
        /// The vendor.
        vendor: Vendor,
        /// Why.
        #[source]
        why: NoUsage,
    },
    /// The CLI may not start, since the lock that holds the member is not as it has to be.
    #[error("{vendor}: {why}")]
    Locked {
        /// The vendor.
        vendor: Vendor,
        /// Why.
        why: Box<dyn StdError + Send + Sync>,
    },
    /// A command of the CLI the adapter runs before a summon gave no answer it reads.
    #[error("{vendor}: {source}")]
    Run {
        /// The vendor.
        vendor: Vendor,
        /// Why.
        source: RunError,
    },
    /// The CLI serves on this machine but its settings do not say how the service is asked for its token, so it cannot
    /// be checked and does not start.
    #[error("{vendor}: its on-machine service is not configured in its settings")]
    Service {
        /// The vendor.
        vendor: Vendor,
    },
    /// The CLI's adapter checks no on-machine service, yet its settings configure one: the table would be read and
    /// then ignored, so the install is refused.
    #[error(
        "{vendor}: its adapter checks no on-machine service, so its settings must configure none"
    )]
    NoService {
        /// The vendor.
        vendor: Vendor,
    },
}

/// One vendor's CLI as the launcher runs it: one headless process per summon, run to its exit. Before each summon
/// the launcher writes `setup`'s files and the skills, then starts `turn`'s process with `env`; each line it prints,
/// on either stream, goes through `heard`.
pub trait Adapter: Send {
    /// The vendor.
    fn vendor(&self) -> Vendor;

    /// The CLI, which makes the words of each start.
    fn program(&self) -> &Program;

    /// Variables the CLI reads, beside the launcher's `HOME`, which is the CLI's home.
    fn env(&self) -> Vec<(&'static str, String)>;

    /// Keeps what the CLI writes outside its `HOME`: an error where a link stands in its place or above it. A CLI that writes
    /// nowhere else keeps nothing.
    fn keep_home(&self) -> Result<(), AdapterError> {
        Ok(())
    }

    /// Whether the CLI is the release that its adapter was tried with: [`AdapterError::Version`] where
    /// it is another one. An adapter that runs with any release asks nothing.
    fn tried(&self) -> Result<(), AdapterError> {
        Ok(())
    }

    /// What a conversation keeps from its start: one that began on another text is not resumed. The card, for a CLI that keeps
    /// nothing else.
    fn binds(&self, card: &Card) -> Result<String, AdapterError> {
        Ok(card.text.clone())
    }

    /// The files written under the CLI's `home` before each summon: its settings and the card. A file the CLI's own
    /// sign-in writes too is rebuilt on what the sign-in left there. A missing sign-in and a command that gave no
    /// answer count as a failed summon; any other error halts the member.
    fn setup(&mut self, card: &Card, home: &Path) -> Result<Vec<Written>, AdapterError>;

    /// How a CLI that serves on this machine is checked before each turn's prompt: every port it opened is asked, by
    /// these settings, and must refuse a call with no token. None for a CLI that serves nowhere.
    fn guard(&self) -> Option<Guarding> {
        None
    }

    /// Whether the CLI's `home` holds a sign-in, by the CLI's own status: [`AdapterError::SignIn`] with the owner's step
    /// where it holds none, another error where the status gave no answer.
    fn signed_in(&self, card: &Card, home: &Path) -> Result<(), AdapterError>;

    /// The folder under the CLI's home it reads skills from.
    fn skills(&self) -> PathBuf;

    /// The process that carries `prompt` for the member `card` names: resuming `conversation` when there is one,
    /// else on a new one, which it names in a line `heard` reads as [`Heard::Started`] or [`Heard::Finished`]. An error
    /// counts as one of `setup` does.
    fn turn(
        &mut self,
        card: &Card,
        conversation: Option<&Conversation>,
        prompt: &str,
    ) -> Result<Turn, AdapterError>;

    /// What one line the CLI printed on `from` means; none for a line that means nothing to the launcher.
    fn heard(&mut self, from: Output, line: &str) -> Option<Heard>;

    /// The model each turn runs on.
    fn model(&self) -> &str;

    /// The tokens a line of the CLI's standard output counts; none for a CLI whose own session files say what each
    /// call used, since the tally reads those.
    fn counted(&self, line: &str) -> Option<Counted>;

    /// How the CLI reports its plan's usage, which the launcher reads after each turn.
    fn usage(&self) -> Box<dyn ReadUsage>;
}
