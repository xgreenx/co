//! Members whose next work goes on in another conversation than they run: they left a piece for the next one, or have a
//! review; and those whose conversation is shortened, since it grew past the size of their role.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    At,
    ChangeName,
    CompanyRoles,
    daemon::Route,
};
use co_store::{
    Plan,
    action::{
        Act,
        Action,
    },
    order::Subtask,
    roster::{
        Member,
        Roster,
        Running,
    },
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Task,
        Tasks,
    },
    worked_on::WorkedOn,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::company::{
    Company,
    CompanyError,
};
use co_store::{
    assignments::{
        Assignment,
        Assignments,
    },
    exchanges::Exchanges,
};

/// The next piece of a member, taken while its conversation held another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TookRow {
    /// The row.
    pub row: Subtask,
    /// When.
    pub at: At,
}

impl TookRow {
    /// That of `next`; none for another piece than a row.
    fn of(next: &Assignment) -> Option<TookRow> {
        let Act::Work(row) = &next.action.act else {
            return None;
        };
        Some(TookRow {
            row: row.clone(),
            at: next.took,
        })
    }

    /// What tells its member to end the turn: while that runs, the chat keeps its conversation.
    pub fn ends_turn(&self) -> String {
        format!("You took {self}. End your turn now: `co` goes on by itself.")
    }
}

impl fmt::Display for TookRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "row `{}` of {}", self.row.row, self.row.task)
    }
}

/// A review that a member has while its conversation is of something else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TookSeat {
    /// The change.
    pub change: ChangeName,
    /// When.
    pub at: At,
}

/// Why nothing needs the memory of a member's conversation any more. It reads as what the member did in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Over {
    /// It worked on one piece and took the next, which goes into another request.
    Took(TookRow),
    /// It has a review, which its chat goes on with in the conversation of that review.
    Seat(TookSeat),
}

impl Over {
    /// Its chat goes on with `next` in another conversation; none for a piece that is neither a row nor a review.
    pub fn next(next: &Assignment) -> Option<Over> {
        let seat = || {
            let (change, _) = next.action.reviewed()?;
            Some(Over::Seat(TookSeat {
                change: change.clone(),
                at: next.took,
            }))
        };
        TookRow::of(next).map(Over::Took).or_else(seat)
    }
}

impl fmt::Display for Over {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Over::Took(took) => write!(f, "took {took}"),
            Over::Seat(took) => write!(f, "have the review of {}", took.change),
        }
    }
}

/// `member.fresh`: the caller, where nothing needs the memory of its conversation any more; none for a member that
/// begins none anew, and for a conversation that is not the one its session goes on in.
pub struct FreshRoute;

impl Route for FreshRoute {
    const NAME: &'static str = "member.fresh";
    type Ask = FreshAsk;
    type Answer = Option<Over>;
}

/// The conversation that a member's program asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreshAsk {
    /// The conversation.
    pub conversation: String,
    /// Whether a program of the chat asks, which can shorten it: only then does `co` begin to follow the session's conversations.
    pub clears: bool,
}

/// `member.shortens`: whether the caller's program shortens the conversation that is asked for now, which is longer than its
/// role's may be.
pub struct ShortensRoute;

impl Route for ShortensRoute {
    const NAME: &'static str = "member.shortens";
    const WRITES: bool = false;
    type Ask = String;
    type Answer = bool;
}

/// `member.reviews`: whether the conversation that is asked for, which the caller's chat runs, was begun for a review. It is
/// compacted later than one of work.
pub struct ReviewsRoute;

impl Route for ReviewsRoute {
    const NAME: &'static str = "member.reviews";
    const WRITES: bool = false;
    type Ask = String;
    type Answer = bool;
}

/// `member.shortened`: what became of the shortening that `member.shortens` asked for. The daemon logs it.
pub struct ShortenedRoute;

impl Route for ShortenedRoute {
    const NAME: &'static str = "member.shortened";
    type Ask = Shortened;
    type Answer = ();
}

/// What became of a shortening.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortened {
    /// The conversation.
    pub conversation: String,
    /// The tokens that it held before, where the program knows.
    pub before: Option<u64>,
    /// Those that it holds now.
    pub after: Option<u64>,
    /// Why it was refused; none where it was done.
    pub refused: Option<String>,
}

/// `member.relaid`: what stands in the conversation that is asked for, which Claude Code compacts now, beside its summary: the
/// review that its member has open. None where that has none.
pub struct RelaidRoute;

impl Route for RelaidRoute {
    const NAME: &'static str = "member.relaid";
    type Ask = String;
    type Answer = Option<Relaid>;
}

/// A review that stands in a conversation again once that is compacted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relaid {
    /// What the member reads of it, behind the summary.
    pub says: String,
    /// The last call of the conversation's start that is kept before the summary, as it was; none where nothing of it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keeps: Option<String>,
    /// What stands behind the summary.
    pub calls: Vec<RelaidCall>,
}

/// A command that was run for a member, and what it printed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelaidCall {
    /// The command.
    pub command: String,
    /// What it printed.
    pub printed: String,
}

/// Where a member begins the row that it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begins {
    /// In its conversation, which was given nothing before, or which its chat keeps for all it does.
    First,
    /// In its conversation, which goes on with it beside what it knows.
    Beside,
    /// In the one of the row.
    Anew,
}

/// Whose chats go on with their next piece in the conversation of that piece.
#[derive(Clone, Copy)]
pub struct FreshStart<'a> {
    /// The staff.
    pub roster: &'a Roster,
    /// The rule that names them; nobody's do where the company has none.
    pub exchanges: Option<&'a Exchanges>,
}

impl FreshStart<'_> {
    /// The conversation that the chat of `session` runs, where that is stored and comes back; none for a chat that nobody
    /// exchanges.
    fn exchanged(&self, session: &str) -> Option<&Running> {
        let member = self.roster.by_session(session)?;
        let is_kept = self.exchanges?.keeps(member, self.roster);
        self.roster.running.get(session).filter(|_| is_kept)
    }

    /// The conversation that `session` runs.
    fn running(&self, session: &str) -> Option<&str> {
        let running = self.roster.running.get(session)?;
        Some(&running.conversation)
    }

    /// Whether the conversations of `member` are stored and come back.
    pub(crate) fn is_exchanged(&self, member: &Member) -> bool {
        self.exchanges.is_some_and(|set| set.may_keep(member))
    }

    /// Where `member`, which worked on the rows of `worked` in its conversation, begins `row` as it takes that: a row that its
    /// conversation does not know in another one, so that no row is worked on over the memory of another. It knows what it was
    /// given, and where nothing says that, what its member wrote something for; a row that was only taken before it began goes on
    /// in the stored one of its own, where there is one. One that knows nothing yet is left for a stored one alone. A chat that
    /// nobody exchanges keeps its conversation.
    pub fn begins(
        &self,
        (member, worked): (&Member, &BTreeMap<Subtask, At>),
        row: &Subtask,
    ) -> Begins {
        let session = &*member.session;
        let Some(running) = self.exchanged(session) else {
            return Begins::First;
        };
        let given = self.roster.known_to(session, &running.conversation);
        let given_rows = given.iter().filter_map(|action| match &action.act {
            Act::Work(row) => Some(row),
            _ => None,
        });
        let mut rows: BTreeSet<&Subtask> = given_rows.collect();
        // A link, a hand-in or a word on another row makes no conversation the one of that row.
        if given.is_empty() {
            rows.extend(worked.keys());
        }
        let work = Action::work(CompanyRoles::position_of(&member.role), row.clone());
        let is_stored = self.roster.is_stored(&work);
        // What was done in this conversation is later than its beginning.
        let is_from_before =
            given.is_empty() && worked.get(row).is_some_and(|at| *at <= running.since);
        if rows.contains(row) && !(is_from_before && is_stored) {
            return Begins::Beside;
        }
        match given.is_empty() && rows.is_empty() && !is_stored {
            true => Begins::First,
            false => Begins::Anew,
        }
    }

    /// Whether `row` of `task`, whose plan is `plan`, begins in another conversation than `session` runs.
    pub(crate) fn leaves_for(
        roster: &Roster,
        (task, plan): (&Task, &Plan),
        session: &str,
        row: &str,
    ) -> bool {
        let running = roster.running.get(session);
        running.is_some_and(|running| task.leaves_for(plan, row, running))
    }

    /// What the conversation was given that the chat of `member` runs, the one that is lent to it for a summary included; none
    /// for a chat that nobody exchanges.
    pub(crate) fn given(&self, member: &Member) -> Option<&[Action]> {
        let session = &*member.session;
        let running = self.exchanged(session)?;
        if let Some(lent) = self.roster.lent.get(session) {
            return Some(&lent.actions);
        }
        Some(self.roster.known_to(session, &running.conversation))
    }

    /// Whether the chat of `member`, whose conversations [are exchanged](FreshStart::is_exchanged), runs one that was given none
    /// of `rows`.
    pub(crate) fn is_strange_to(
        &self,
        member: &Member,
        rows: &BTreeSet<Subtask>,
    ) -> bool {
        let session = &*member.session;
        let running = self.running(session);
        let given = running.map(|running| self.roster.known_to(session, running));
        let is_one =
            |action: &Action| matches!(&action.act, Act::Work(row) if rows.contains(row));
        !given.unwrap_or_default().iter().any(is_one)
    }

    /// The conversation that `member`, who did what `worked` tells in it and leaves it for no other piece yet, leaves as it takes
    /// `row` again, which it has still. None where the one that it runs knows the row.
    pub(crate) fn goes_back(
        &self,
        (member, worked): (&Member, &WorkedOn),
        row: &Subtask,
    ) -> Option<String> {
        let comes_back = self.begins((member, &worked.rows), row) == Begins::Anew;
        let left = self.running(&member.session).filter(|_| comes_back)?;
        Some(left.to_owned())
    }

    /// What `session` did for rows since its conversation began, as `tasks` tell; nothing for a chat that nobody exchanges.
    pub(crate) fn worked_in(&self, tasks: &[Arc<Task>], session: &str) -> WorkedOn {
        let running = self.exchanged(session);
        running.map_or_else(WorkedOn::default, |running| {
            WorkedOn::since(tasks, session, running)
        })
    }

    /// The row that `session` took and goes on with in another conversation than it runs, by the logs `tasks` and the plans of
    /// `store`; none for a chat that nobody exchanges.
    pub fn next(
        &self,
        store: &impl Tasks,
        tasks: &[Arc<Task>],
        session: &str,
    ) -> Result<Option<TookRow>, StoreError> {
        let chats = self.exchanges.map(|set| set.of_staff(self.roster));
        let chats = chats.unwrap_or_default();
        let have = Assignments::rows(store, tasks, (self.roster, &chats))?;
        Ok(have.next(session).and_then(TookRow::of))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The row that the chat of `session` goes on with once the turn is over, as [`FreshStart::next`] finds it.
    pub fn next_row(
        &self,
        roster: &Roster,
        session: &str,
    ) -> Result<Option<TookRow>, CompanyError> {
        let exchanges = Exchanges::of(self.build)?;
        let fresh = FreshStart {
            roster,
            exchanges: exchanges.as_ref(),
        };
        let store = self.store.as_ref();
        Ok(fresh.next(store, &store.tasks()?.tasks, session)?)
    }
}
