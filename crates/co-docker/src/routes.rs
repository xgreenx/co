//! What a member asks of the machine, and how it stands.

use std::path::PathBuf;

use co_core::{
    OneLine as _,
    Refusal,
    Refuses,
    TaskId,
    daemon::Route,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    holds::{
        Hold,
        HoldError,
    },
    kernel::KernelSeen,
    machine::Machine,
    rules::{
        DockerRules,
        Mount,
    },
};

/// The most characters a reason has.
const LONGEST: usize = 200;

/// What a hold is for: one line without a control character.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Because(String);

/// Why a text is no reason for a hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a reason is one line of 1 to {LONGEST} characters")]
pub struct NoReason;

impl Because {
    /// The reason.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Because {
    type Error = NoReason;

    fn try_from(text: String) -> Result<Because, NoReason> {
        let text = text.trim();
        let fits = (1..=LONGEST).contains(&text.chars().count()) && text.is_one_line();
        fits.then(|| Because(text.to_owned())).ok_or(NoReason)
    }
}

impl From<Because> for String {
    fn from(because: Because) -> String {
        because.0
    }
}

/// `docker.hold`: the machine runs for the caller until a time; answered once Docker answers.
pub struct HoldRoute;

impl Route for HoldRoute {
    const NAME: &'static str = "docker.hold";
    type Ask = AskHold;
    type Answer = Held;
    const WRITES: bool = true;
}

/// The hold a member asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskHold {
    /// The task it is for.
    pub task: TaskId,
    /// What for.
    pub because: Because,
    /// For how long; none asks for the longest time the settings allow.
    pub span: Option<SignedDuration>,
}

/// `docker.extend`: the caller's hold ends later.
pub struct ExtendRoute;

impl Route for ExtendRoute {
    const NAME: &'static str = "docker.extend";
    type Ask = AskExtend;
    type Answer = Timestamp;
    const WRITES: bool = true;
}

/// The longer time a member asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskExtend {
    /// The task of its hold.
    pub task: TaskId,
    /// How long from now on; none asks for the longest time the settings allow.
    pub span: Option<SignedDuration>,
}

/// `docker.done`: the caller's hold ends now; answers whether there was one.
pub struct DoneRoute;

impl Route for DoneRoute {
    const NAME: &'static str = "docker.done";
    type Ask = TaskId;
    type Answer = bool;
    const WRITES: bool = true;
}

/// `docker.look`: how the machine stands. It waits for no start and no stop.
pub struct LookRoute;

impl Route for LookRoute {
    const NAME: &'static str = "docker.look";
    type Ask = ();
    type Answer = Stands;
    const WRITES: bool = false;
}

/// A hold that was given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// When it ends.
    pub until: Timestamp,
    /// The names of the containers that ran as the hold was given, other members' among them.
    pub running: Vec<String>,
    /// Whether the machine was on its way off, so that what ran in it was stopped.
    pub stopped: bool,
}

/// Why a hold is not given, or not made longer.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotHeld {
    /// The rule of the holds.
    #[error(transparent)]
    Rule(#[from] HoldError),
    /// The owner stopped all work.
    #[error("all work is stopped, so Docker doesn't start until it goes on")]
    Stopped,
    /// The machine did not start, or Docker in it does not answer; the hold is gone.
    #[error("Docker didn't start, and your hold is gone: {0}")]
    Start(String),
    /// Docker does not answer; the hold its holder had before stands.
    #[error("Docker does not answer; your hold stands until {}: {error}", .until.strftime("%H:%M UTC"))]
    Silent {
        /// When the hold ends.
        until: Timestamp,
        /// What the call said.
        error: String,
    },
    /// The daemon could not read or write what it needs.
    #[error("{0}")]
    Daemon(String),
}

impl Refuses for NotHeld {}

/// Whether the machine runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Power {
    /// Nobody has looked yet, or the last look failed.
    Unknown,
    /// It is off.
    Off,
    /// It starts.
    Starting,
    /// It runs.
    On,
    /// It goes off.
    Stopping,
}

/// How the machine stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stands {
    /// Whether it runs.
    pub power: Power,
    /// Since when it is on, as far as the daemon saw; none while it is off.
    pub on_since: Option<Timestamp>,
    /// Who holds it.
    pub holds: Vec<Hold>,
    /// When it goes off unless somebody holds it before; none while it is held or off.
    pub off_at: Option<Timestamp>,
    /// Why the owner's last wish came to nothing.
    pub refused: Option<String>,
    /// What it is given.
    pub given: Given,
    /// Its kernel, as Docker named it last; none before it has.
    pub kernel: Option<KernelSeen>,
}

/// What the settings give the machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Given {
    /// Its processor cores.
    pub cores: u32,
    /// Its memory, in GiB.
    pub memory_gib: u32,
    /// The folders its containers see.
    pub mounts: Vec<Mount>,
    /// How long one hold lasts at most.
    pub longest: SignedDuration,
}

impl Stands {
    /// The folders of this computer that containers can see once `machine`, off now, starts again, by whoever starts
    /// it; none unless it is off and its settings say so.
    pub fn sees_next(&self, machine: &Machine<'_>) -> Option<Vec<PathBuf>> {
        if self.power != Power::Off {
            return None;
        }
        let mut folders = machine
            .mounted()
            .inspect_err(|error| tracing::warn!(%error, "docker: what its containers can see is not known"))
            .ok()?;
        let given = self.given.mounts.iter();
        folders.extend(given.map(|mount| machine.home.path().join(mount.path.as_path())));
        Some(folders)
    }
}

impl From<Given> for Stands {
    /// How it stands before the first look at it.
    fn from(given: Given) -> Stands {
        Stands {
            power: Power::Unknown,
            on_since: None,
            holds: Vec::new(),
            off_at: None,
            refused: None,
            given,
            kernel: None,
        }
    }
}

impl From<&DockerRules> for Given {
    fn from(rules: &DockerRules) -> Given {
        Given {
            cores: rules.cores.get(),
            memory_gib: rules.memory_gib.get(),
            mounts: rules.mounts.clone(),
            longest: rules.longest,
        }
    }
}

/// What the owner wants of the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wish {
    /// It runs for the longest time from now on, whatever members hold.
    Hold,
    /// The owner needs it no more.
    Done,
}

/// The machine, as the owner's page shows it and asks for it.
pub trait OwnersMachine: Send + Sync {
    /// How it stands. It waits for no start and no stop.
    fn stands(&self) -> Stands;

    /// Asks for `wish` and waits for nothing: how the machine stands says what became of it.
    fn wish(&self, wish: Wish) -> Result<(), Refusal>;
}
