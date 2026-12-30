//! Why a request has no open seat, as the last pass of the duty found it.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    ChangeId,
    ChangeName,
};
use co_messages::queue::HeldPr;
use co_store::LastMover;

/// What keeps the seats of a request closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shut {
    /// The duty has not looked yet since the daemon started.
    Starting,
    /// GitHub did not tell how it stands, or its reviews did not read.
    Unread,
    /// The settings call no reviewers.
    NotCalled,
    /// An open blocker or blocking question of its task links it.
    Blocked,
    /// This hold stands for a finding.
    Held(Box<HeldPr>),
    /// It is a draft.
    Draft,
    /// The work of its task is stopped.
    Stopped,
    /// These open tasks link it, and none of them alone.
    Shared(Vec<String>),
    /// It merged or closed, or no open task has it.
    Over,
    /// These asked for changes at its newest commit, by name.
    Changes(Vec<String>),
    /// All its reviews are in.
    Reviewed {
        /// Whose move it was found to wait for; none where nobody looked yet.
        next: Option<LastMover>,
    },
}

impl fmt::Display for Shut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Shut::Starting => {
                f.write_str("`co` started just now and reads the requests: try again in a minute")
            }
            Shut::Unread => f.write_str(
                "GitHub or its task did not tell how it stands: `co` reads it again within minutes",
            ),
            Shut::NotCalled => f.write_str(
                "`reviewers_called` of routing.toml calls nobody yet, so its author asks its reviewers",
            ),
            Shut::Blocked => {
                f.write_str("an open question or blocker of its task links it, and its end opens them")
            }
            Shut::Held(hold) => write!(f, "{hold}"),
            Shut::Draft => f.write_str("it is a draft, and its author makes it ready"),
            Shut::Stopped => {
                f.write_str("the work of its task is stopped, and the end of the stop opens them")
            }
            Shut::Shared(tasks) => write!(
                f,
                "{} link it, and `co` calls for a request of one open task alone",
                tasks.join(" and ")
            ),
            Shut::Over => f.write_str("it merged or closed, or no open task has it"),
            Shut::Changes(by) => {
                write!(f, "its author answers the changes of {}", by.join(" and "))
            }
            Shut::Reviewed { next: None } => f.write_str("all its reviews are in"),
            Shut::Reviewed { next: Some(next) } => {
                write!(f, "all its reviews are in, and the next move is of {next}")
            }
        }
    }
}

/// What keeps the seats closed of each request that a pass left out.
#[derive(Debug, Default)]
pub(crate) struct Closed(BTreeMap<ChangeName, Shut>);

impl Closed {
    /// Adds that `why` keeps those of `change` closed, which goes by its `number` too where it has one.
    pub(crate) fn add(
        &mut self,
        change: &ChangeName,
        number: Option<ChangeId>,
        why: Shut,
    ) {
        if let Some(number) = number {
            self.0.insert(ChangeName::Number(number), why.clone());
        }
        self.0.insert(change.clone(), why);
    }

    /// What keeps those of `change` closed; none where the pass did not leave it out.
    pub(crate) fn why(&self, change: &ChangeName) -> Option<&Shut> {
        self.0.get(change)
    }
}
