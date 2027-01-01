//! What a member does in one conversation: the act of a role on one thing.

use std::{
    collections::BTreeSet,
    fmt,
    num::NonZeroU8,
    str::FromStr,
};

use co_core::{
    ARCHITECT,
    ChangeName,
    PullRequestRef,
    Refuses,
    RoleKey,
    TaskId,
};
use thiserror::Error;

mod endings;
mod in_chat;

pub use endings::Endings;
pub use in_chat::{
    ChatsRoute,
    InChat,
};

use crate::order::Subtask;

/// The folder of the daemon's own in which a conversation lies that no chat holds, by the key of its action.
pub const STORED: &str = "conversations";
/// The folder in that one of the conversations that were given no action, by the session of the chat that ran them.
pub const UNNAMED: &str = ".unnamed";

/// The key that a conversation, a message and a chat are kept by: `<role>/<act>/<what it is done on>`, such as
/// `developer/work/T-0001/Menu`, `security-auditor/review/acme/shop#7` or `developer/review/C-0001`. Each has one text.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct Action {
    /// The role whose act it is: of a review the one that it counts for.
    pub role: RoleKey,
    /// The act.
    pub act: Act,
}

/// An act with what it is done on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Act {
    /// The work on a row and on its request, its mends among it. A piece of several rows goes under its first one.
    Work(Subtask),
    /// The review of a change.
    Review {
        /// The change, by its request where one shows it.
        change: ChangeName,
        /// Which seat, where the role has several on the change: none for the first.
        seat: Option<NonZeroU8>,
    },
    /// Whether a decision of the owner's covers a change.
    Cover(ChangeName),
    /// The design of a row, which one architect writes. An older log holds several of one row, by members of any role.
    Draft {
        /// The row.
        row: Subtask,
        /// Which of them, from 1.
        seat: NonZeroU8,
    },
    /// The agreement of a role to the plan of a task.
    Agree(TaskId),
    /// The last look at what a row built, where it is live.
    Look(Subtask),
    /// The answers of a role on what the row of that name, or a subject of the task that no row has, asks of it. Whoever asks
    /// types the subject, so [`Act::names_research`] bounds it.
    Research(Subtask),
    /// An act that this version does not know, kept as it is written.
    Other {
        /// Its name.
        kind: String,
        /// What it is done on.
        on: String,
    },
}

/// A text that names no action.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{0:?} names no action: work on a row is `developer/work/T-0001/Menu`, a review `developer/review/acme/shop#7`"
)]
pub struct ActionError(String);

impl Refuses for ActionError {}

/// How a change is written in a key: its request as `acme/shop#7`, without a link's own slashes.
struct Short<'c>(&'c ChangeName);

impl Short<'_> {
    fn read(text: &str) -> Option<ChangeName> {
        Some(match text.split_once('#') {
            Some((repo, number)) => ChangeName::from(PullRequestRef {
                repo: repo.parse().ok()?,
                number: number.parse().ok()?,
            }),
            None => ChangeName::Number(text.parse().ok()?),
        })
    }
}

impl fmt::Display for Short<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            ChangeName::Number(number) => number.fmt(f),
            ChangeName::PullRequest(pr) => write!(f, "{}#{}", pr.repo, pr.number),
        }
    }
}

impl Act {
    /// The most signs of the name of a research: a file is named by it, with an ending of its own.
    pub const RESEARCH_NAME: usize = 64;

    /// Whether `name` can be that of a research: letters, digits, `.`, `-` and `_` of ASCII, the first a letter or a digit. It
    /// stands in commands to run and names a file.
    pub fn names_research(name: &str) -> bool {
        let is_sign = |sign: char| sign.is_ascii_alphanumeric() || ".-_".contains(sign);
        name.len() <= Act::RESEARCH_NAME
            && name.starts_with(|first: char| first.is_ascii_alphanumeric())
            && name.chars().all(is_sign)
    }

    /// The one of `kind` that is done `on` that.
    fn read(kind: &str, on: &str) -> Option<Act> {
        Some(match kind {
            "work" => Act::Work(on.parse().ok()?),
            "review" => {
                let number = on.find('#').unwrap_or_default();
                let (change, seat) = match on[number..].split_once('/') {
                    Some((count, seat)) => {
                        (&on[..number + count.len()], Some(seat.parse().ok()?))
                    }
                    None => (on, None),
                };
                // The first one has one text, without a number.
                seat.is_none_or(|seat| seat > NonZeroU8::MIN)
                    .then_some(())?;
                Act::Review {
                    change: Short::read(change)?,
                    seat,
                }
            }
            "cover" => Act::Cover(Short::read(on)?),
            "draft" => {
                let (row, seat) = on.rsplit_once('/')?;
                Act::Draft {
                    row: row.parse().ok()?,
                    seat: seat.parse().ok()?,
                }
            }
            "agree" => Act::Agree(on.parse().ok()?),
            "look" => Act::Look(on.parse().ok()?),
            "research" => {
                let subject: Subtask = on.parse().ok()?;
                Act::names_research(&subject.row).then_some(())?;
                Act::Research(subject)
            }
            kind => Act::Other {
                kind: kind.to_owned(),
                on: on.to_owned(),
            },
        })
    }
}

impl fmt::Display for Act {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Act::Work(row) => write!(f, "work/{row}"),
            Act::Review { change, seat } => {
                write!(f, "review/{}", Short(change))?;
                seat.map_or(Ok(()), |seat| write!(f, "/{seat}"))
            }
            Act::Cover(change) => write!(f, "cover/{}", Short(change)),
            Act::Draft { row, seat } => write!(f, "draft/{row}/{seat}"),
            Act::Agree(task) => write!(f, "agree/{task}"),
            Act::Look(row) => write!(f, "look/{row}"),
            Act::Research(on) => write!(f, "research/{on}"),
            Act::Other { kind, on } => write!(f, "{kind}/{on}"),
        }
    }
}

impl Action {
    /// The work of `role` on `row`.
    pub fn work(role: impl Into<RoleKey>, row: Subtask) -> Action {
        Action {
            role: role.into(),
            act: Act::Work(row),
        }
    }

    /// The design of `row`, which one architect writes.
    pub fn design(row: Subtask) -> Action {
        Action {
            role: ARCHITECT.into(),
            act: Act::Draft {
                row,
                seat: NonZeroU8::MIN,
            },
        }
    }

    /// The review of `change` in the first seat of `role`.
    pub fn review(role: impl Into<RoleKey>, change: ChangeName) -> Action {
        Action {
            role: role.into(),
            act: Act::Review { change, seat: None },
        }
    }

    /// The questions to `role` on `subject`: a row, or another subject of its task.
    pub fn research(role: impl Into<RoleKey>, subject: Subtask) -> Action {
        Action {
            role: role.into(),
            act: Act::Research(subject),
        }
    }

    /// Whether it is another one than `other`, and their texts differ only in case: a disk may take the files of both for one.
    pub fn is_miswritten(&self, other: &Action) -> bool {
        self != other && self.to_string().eq_ignore_ascii_case(&other.to_string())
    }

    /// The one of all that a conversation has `known` by which it is kept: the first, for which it was begun. That of a review is
    /// never kept by a row that was taken in it, whose own lies there.
    pub fn keeper(known: &[Action]) -> Option<&Action> {
        known.first()
    }

    /// The change that it reviews, with the role that the review counts for; none for another act.
    pub fn reviewed(&self) -> Option<(&ChangeName, &RoleKey)> {
        match &self.act {
            Act::Review { change, .. } => Some((change, &self.role)),
            _ => None,
        }
    }

    /// The role that its review counts for, where it is one of the change that has `names`.
    pub fn reviews(&self, names: &BTreeSet<ChangeName>) -> Option<&RoleKey> {
        let (change, role) = self.reviewed()?;
        names.contains(change).then_some(role)
    }
}

impl FromStr for Action {
    type Err = ActionError;

    fn from_str(text: &str) -> Result<Action, ActionError> {
        // It names a file too, so no part of it leads out of its folder. A row or a repository has any other name.
        let is_part = |part: &str| {
            let is_sign = |sign: char| !sign.is_whitespace() && !sign.is_control();
            !["", ".", ".."].contains(&part) && part.chars().all(is_sign)
        };
        let read = || {
            let (role, act) = text.split_once('/')?;
            let (kind, on) = act.split_once('/')?;
            let is_kind = kind.chars().all(|sign| sign.is_ascii_lowercase());
            (is_kind && text.split('/').all(is_part)).then_some(())?;
            Some(Action {
                role: role.into(),
                act: Act::read(kind, on)?,
            })
        };
        let read = read();
        // A number with a nought before it, or a name in capitals, would be a second text of the same one.
        read.filter(|read| read.to_string() == text)
            .ok_or_else(|| ActionError(text.to_owned()))
    }
}

co_core::as_text!(Action);

impl Action {
    /// Whether `address`, as a message's record holds it, is an action's key: a member's session has no slash.
    pub fn is_named(address: &str) -> bool {
        address.contains('/')
    }

    /// Where its messages lie: the work on a row at the row, whatever role a key tells, since one member has it at a time;
    /// any other act at its key.
    pub fn place(&self) -> String {
        match &self.act {
            Act::Work(row) => row.to_string(),
            _ => self.to_string(),
        }
    }

    /// Where the messages to `address` lie, which a message's record holds: a member's with the member.
    pub fn place_of(address: &str) -> String {
        match address.parse::<Action>() {
            Ok(action) => action.place(),
            Err(_) => address.to_owned(),
        }
    }
}

impl Act {
    /// The row it is done on, or the subject beside the rows that a research names; none for an act on anything else.
    pub fn row(&self) -> Option<&Subtask> {
        match self {
            Act::Work(row)
            | Act::Draft { row, .. }
            | Act::Look(row)
            | Act::Research(row) => Some(row),
            Act::Review { .. } | Act::Cover(_) | Act::Agree(_) | Act::Other { .. } => {
                None
            }
        }
    }

    /// The change it is done on; none for an act on anything else.
    pub fn change(&self) -> Option<&ChangeName> {
        match self {
            Act::Review { change, .. } | Act::Cover(change) => Some(change),
            Act::Work(_)
            | Act::Draft { .. }
            | Act::Agree(_)
            | Act::Look(_)
            | Act::Research(_)
            | Act::Other { .. } => None,
        }
    }
}

impl Action {
    /// Whether a person who types `text` means it: a row alone names the work on it.
    pub fn is_typed(&self, text: &str) -> bool {
        text.parse().is_ok_and(|typed| match typed {
            NamedAction::Key(action) => action.place() == self.place(),
            NamedAction::Row(row) => self.act == Act::Work(row),
        })
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.role, self.act)
    }
}

/// An action as a person types it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum NamedAction {
    /// By its key, or by the link of a request with the role behind a `#`.
    Key(Action),
    /// By a row alone: the work on it, in the role of whoever has it.
    Row(Subtask),
}

/// A text that a person typed for an action, and that names none.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{0:?} names no action: type a row, `T-0001/Menu`, or a request with the role, \
     `https://github.com/acme/shop/pull/7#developer`"
)]
pub struct NamedActionError(String);

impl Refuses for NamedActionError {}

impl FromStr for NamedAction {
    type Err = NamedActionError;

    fn from_str(text: &str) -> Result<NamedAction, NamedActionError> {
        if let Ok(row) = text.parse() {
            return Ok(NamedAction::Row(row));
        }
        let by_link = || {
            let (change, role) = text.split_once('#')?;
            let action = Action::review(role, change.parse().ok()?);
            action.to_string().parse().ok()
        };
        let key = text.parse().ok().or_else(by_link);
        key.map(NamedAction::Key)
            .ok_or_else(|| NamedActionError(text.to_owned()))
    }
}

co_core::as_text!(NamedAction);

impl fmt::Display for NamedAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NamedAction::Key(action) => action.fmt(f),
            NamedAction::Row(row) => row.fmt(f),
        }
    }
}
