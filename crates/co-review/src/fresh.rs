//! Members whose next work goes on in another conversation than they run: they left a piece for the next one, or have a
//! review; and team leads whose conversation grew too long.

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
    TEAM_LEAD,
    daemon::Route,
};
use co_messages::messages::left_open::LeftOpen;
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
    fresh_reviews::{
        FreshLeads,
        LastCall,
    },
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

/// A team lead's conversation that grew past what the company says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Long {
    /// When it began.
    pub since: At,
    /// The tokens that its last call read.
    pub tokens: u64,
}

/// Why nothing needs the memory of a member's conversation any more. It reads as what the member did in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Over {
    /// It worked on one piece and took the next, which goes into another request.
    Took(TookRow),
    /// It has a review, which its chat goes on with in the conversation of that review.
    Seat(TookSeat),
    /// It leads, and each call reads too much.
    Long(Long),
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
            Over::Long(Long { tokens, .. }) => {
                write!(f, "read {tokens} tokens at each call")
            }
        }
    }
}

/// A member whose memory nothing needs any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    /// What it did in its conversation, which is over.
    pub over: Over,
    /// What it left open by message.
    pub left_open: LeftOpen,
}

impl From<Over> for Due {
    fn from(over: Over) -> Due {
        Due {
            over,
            left_open: LeftOpen::default(),
        }
    }
}

impl Due {
    /// `member` with the conversation that it runs since `since`, whose last call was `last`, by the rule of `leads`; none
    /// for one that is no team lead, and while the conversation is short.
    pub fn of_lead(
        leads: FreshLeads,
        member: &Member,
        since: At,
        last: LastCall,
    ) -> Option<Due> {
        let tokens = last.tokens;
        (member.role == TEAM_LEAD && tokens > leads.over)
            .then(|| Over::Long(Long { since, tokens }).into())
    }

    /// Whether its next piece is known and goes on in another conversation than this one.
    pub fn moves(&self) -> bool {
        matches!(self.over, Over::Took(_) | Over::Seat(_))
    }

    /// The same, knowing what the member left open by message; none while it is in the middle of a review, which it knows
    /// from this conversation alone. The next piece waits for none.
    pub fn leaving(self, left_open: LeftOpen) -> Option<Due> {
        let long = matches!(self.over, Over::Long(_));
        (!(long && left_open.reviews)).then_some(Due { left_open, ..self })
    }

    /// What the empty conversation of a team lead reads first.
    pub fn begins(&self) -> String {
        format!(
            "This conversation is new: you {} in the last one, whose memory is gone. Go on from the overview that came as it \
             started; `co staff overview` prints it anew.{}",
            self.over, self.left_open
        )
    }
}

/// `member.fresh`: the caller, where nothing needs the memory of its conversation any more; none for a member that
/// begins none anew, and for a conversation that is not the one its session goes on in.
pub struct FreshRoute;

impl Route for FreshRoute {
    const NAME: &'static str = "member.fresh";
    type Ask = FreshAsk;
    type Answer = Option<Due>;
}

/// The conversation that a member's program asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreshAsk {
    /// The conversation.
    pub conversation: String,
    /// Whether the program that asks can clear it: only then does `co` begin to follow the session's conversations.
    pub clears: bool,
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
    /// The sessions of those chats, each with the moment its conversation began.
    fn since(&self) -> BTreeMap<&str, At> {
        let Some(set) = self.exchanges else {
            return BTreeMap::new();
        };
        let members = self.roster.members().iter();
        let kept = members.filter(|member| set.keeps(member, self.roster));
        let since = kept.filter_map(|member| {
            let session = member.session.as_str();
            Some((session, self.roster.running.get(session)?.since))
        });
        since.collect()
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
    /// given, and where nothing says that, what its member wrote something for. One that knows nothing yet is left for a stored
    /// one alone. A chat that nobody exchanges keeps its conversation.
    pub fn begins(
        &self,
        (member, worked): (&Member, &BTreeMap<Subtask, At>),
        row: &Subtask,
    ) -> Begins {
        let session = &*member.session;
        if !self.since().contains_key(session) {
            return Begins::First;
        }
        let given = self
            .running(session)
            .map(|conversation| self.roster.known_to(session, conversation));
        let given = given.unwrap_or_default();
        let given_rows = given.iter().filter_map(|action| match &action.act {
            Act::Work(row) => Some(row),
            _ => None,
        });
        let mut rows: BTreeSet<&Subtask> = given_rows.collect();
        // A link, a hand-in or a word on another row makes no conversation the one of that row.
        if given.is_empty() {
            rows.extend(worked.keys());
        }
        if rows.contains(row) {
            return Begins::Beside;
        }
        let work = Action::work(CompanyRoles::position_of(&member.role), row.clone());
        match given.is_empty() && rows.is_empty() && !self.roster.is_stored(&work) {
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
        if !self.is_exchanged(member) || !self.since().contains_key(session) {
            return None;
        }
        if let Some(lent) = self.roster.lent.get(session) {
            return Some(&lent.actions);
        }
        Some(self.roster.known_to(session, self.running(session)?))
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
        let running = self.roster.running.get(session);
        let running = running.filter(|_| self.since().contains_key(session));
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
