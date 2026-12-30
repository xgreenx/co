//! Whether an act is of the piece that its member's chat works on: a chat whose conversations are exchanged goes on with each
//! row and each review in the conversation of that one.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    ChangeName,
    Refusal,
    Repo,
    TaskId,
    daemon::Route,
};
use co_store::{
    Row,
    action::{
        Act,
        Action,
    },
    exchanges::Exchanges,
    order::Subtask,
    roster::{
        Member,
        Roster,
    },
    store::ReadStore,
    task::{
        Of,
        Tasks as _,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    at_rest::GoesBack,
    company::{
        Company,
        CompanyError,
    },
    fresh::FreshStart,
};

/// `chat.strange`: whether an act of the caller is of another piece than its chat works on.
pub struct StrangeRoute;

impl Route for StrangeRoute {
    const NAME: &'static str = "chat.strange";
    type Ask = ActOn;
    type Answer = GoesOn<Strange>;
    const WRITES: bool = false;
}

/// Where the piece that an act is of goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoesOn<T> {
    /// Nobody can tell yet: no row is known of what the act is on, or not what the chat was given.
    Unknown,
    /// In the caller's chat.
    Here,
    /// Elsewhere, as this says.
    Elsewhere(T),
}

impl<T> GoesOn<T> {
    /// The same with what `says` makes of where else it goes on.
    pub fn map<U>(self, says: impl FnOnce(T) -> U) -> GoesOn<U> {
        match self {
            GoesOn::Unknown => GoesOn::Unknown,
            GoesOn::Here => GoesOn::Here,
            GoesOn::Elsewhere(to) => GoesOn::Elsewhere(says(to)),
        }
    }

    /// What says where else it goes on; none where it goes on here, or where nobody can tell.
    pub fn elsewhere(self) -> Option<T> {
        match self {
            GoesOn::Unknown | GoesOn::Here => None,
            GoesOn::Elsewhere(to) => Some(to),
        }
    }
}

/// Whether an act is work or a verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Does {
    /// It goes on with the rows, as a hand-in, a push and a finish do: a conversation of their review alone is not theirs.
    Work,
    /// It judges the changes: the author's from the work, everybody else's from the review.
    Judges,
}

/// What an act is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActOn {
    /// What it does there.
    pub does: Does,
    /// The rows that it names, of one task.
    pub rows: Vec<Subtask>,
    /// The changes.
    pub changes: Vec<ChangeName>,
    /// The branches, each of a repository: an open request stands for each that has one.
    pub branches: Vec<(Repo, String)>,
}

impl ActOn {
    /// One that goes on with rows, none named yet.
    pub fn work() -> ActOn {
        ActOn {
            does: Does::Work,
            rows: Vec::new(),
            changes: Vec::new(),
            branches: Vec::new(),
        }
    }

    /// A verdict on `change`.
    pub fn judges(change: ChangeName) -> ActOn {
        ActOn {
            does: Does::Judges,
            ..ActOn::work().change(change)
        }
    }

    /// `change` too.
    pub fn change(mut self, change: ChangeName) -> ActOn {
        self.changes.push(change);
        self
    }

    /// The rows `named` of `task`, each by the first word of its name.
    pub fn rows(
        mut self,
        task: &TaskId,
        named: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> ActOn {
        let rows = named.into_iter().map(|name| Subtask {
            task: task.clone(),
            row: Row::id_of(name.as_ref().split_whitespace().next().unwrap_or_default())
                .to_owned(),
        });
        self.rows.extend(rows);
        self
    }
}

/// An act of another piece than the chat works on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Strange {
    /// The piece that it is of.
    pub to: Piece,
    /// What it does there.
    pub does: Does,
    /// Why the chat can't come to the conversation of that piece now; none where a take brings it there.
    pub stays: Option<String>,
}

/// A piece of its member's that the chat does not work on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Piece {
    /// The work on this row, which its member has.
    Row(Subtask),
    /// The review of this change, whose seat its member has.
    Review(ChangeName),
}

impl fmt::Display for Piece {
    /// How its member goes on with it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Piece::Row(row) => GoesBack(row).fmt(f),
            Piece::Review(change) => {
                let kind = match change {
                    ChangeName::PullRequest(_) => "pr",
                    ChangeName::Number(_) => "change",
                };
                write!(
                    f,
                    "Do nothing for it here: `co {kind} take {change}` goes on with it in its own conversation and ends your turn"
                )
            }
        }
    }
}

impl fmt::Display for Strange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match &self.to {
            Piece::Row(row) => row.to_string(),
            Piece::Review(change) => format!("the review of {change}"),
        };
        write!(f, "this chat works on something else than {what}. ")?;
        match &self.stays {
            None => {
                write!(f, "{}.", self.to)?;
                match self.does {
                    Does::Work => Ok(()),
                    // A fault found late is not to wait for the chat.
                    Does::Judges => f.write_str(
                        " What must not merge meanwhile, `co pr hold` keeps from it at once.",
                    ),
                }
            }
            Some(why) => write!(f, "It goes on here all the same, since {why}."),
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The piece of `member` that an act `on` that is of, where its chat runs a conversation that was given something else.
    /// `has_seat` tells whether it has a seat of the review of a change. Unknown where nobody exchanges the chat or knows what
    /// its conversation was given, and where the act is on no row. Here where one thing that the act is on is the chat's own,
    /// and where no take would bring another conversation: the member has no open row and no seat there.
    pub fn strange_to(
        &self,
        (member, roster): (&Member, &Roster),
        on: &ActOn,
        has_seat: impl Fn(&ChangeName) -> bool,
    ) -> Result<GoesOn<Piece>, CompanyError> {
        let exchanges = Exchanges::of(self.build)?;
        let fresh = FreshStart {
            exchanges: exchanges.as_ref(),
            ..self.fresh_start(roster)
        };
        let Some(given) = fresh.given(member).filter(|given| !given.is_empty()) else {
            return Ok(GoesOn::Unknown);
        };
        let store = self.store.as_ref();
        let mut rows = on.rows.clone();
        let mut wrote = false;
        if !on.changes.is_empty() {
            let tasks = store.tasks()?.tasks;
            for (change, task) in on
                .changes
                .iter()
                .flat_map(|change| tasks.iter().map(move |task| (change, task)))
            {
                let names = task.names_of(change);
                // The word on a decision about a change is a verdict on it too.
                let judges = |action: &Action| {
                    let on = action.act.change();
                    on.is_some_and(|change| names.contains(change))
                };
                if on.does == Does::Judges && given.iter().any(judges) {
                    return Ok(GoesOn::Here);
                }
                wrote |=
                    task.self_reviewer(change) == Some(task.member_id(&member.session));
                let of = task.rows_of(change, Of::Any);
                if of.is_empty() {
                    continue;
                }
                let id: TaskId = task.id.parse().map_err(Refusal::of)?;
                rows.extend(of.iter().map(|row| Subtask {
                    task: id.clone(),
                    row: row.clone(),
                }));
            }
        }
        // Who wrote a change judges it from the work, and everybody else from the review alone.
        if on.does == Does::Judges
            && !wrote
            && let Some(change) = on.changes.iter().find(|change| has_seat(change))
        {
            return Ok(GoesOn::Elsewhere(Piece::Review(change.clone())));
        }
        let mut whose = GoesOn::Unknown;
        for row in rows {
            let task = store.shared(row.task.as_str())?;
            let piece = task.piece_of(&row.row).into_iter().chain([&*row.row]);
            let piece: BTreeSet<&str> = piece.collect();
            let knows = |action: &Action| matches!(&action.act, Act::Work(of) if of.task == row.task && piece.contains(&*of.row));
            if given.iter().any(knows) {
                return Ok(GoesOn::Here);
            }
            let open = store.plan(row.task.as_str())?.open_row(&row.row);
            if !matches!(whose, GoesOn::Elsewhere(_)) {
                let is_own =
                    open.is_some_and(|open| task.is_taken_by(&open, &member.name));
                whose = match is_own {
                    true => GoesOn::Elsewhere(Piece::Row(row)),
                    false => GoesOn::Here,
                };
            }
        }
        Ok(whose)
    }
}
