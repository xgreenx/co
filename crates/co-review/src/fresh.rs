//! Members whose next work goes on in another conversation than they run: they left a piece for the next one, or have a
//! review; and team leads whose conversation grew too long.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    iter,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    ChangeName,
    CompanyRoles,
    Event,
    PullRequestRef,
    TEAM_LEAD,
    TaskId,
    VerdictAct,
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
        Of,
        Task,
        Tasks,
    },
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

/// What a member did for rows in its conversation.
#[derive(Debug, Default)]
pub(crate) struct WorkedOn {
    /// Each row that it wrote something for, with when it last did; none that it let go, whose account went with it.
    pub(crate) rows: BTreeMap<Subtask, At>,
    /// The last piece that it took to begin it in another conversation, of those that it has still and that are not over.
    pub(crate) next: Option<TookRow>,
}

impl WorkedOn {
    /// What `events` tell, a member's own with their tasks, the oldest first, after its `conversation` began with the rows
    /// `began`; `store` has the plans, which tell whether a piece is still ahead.
    fn of(
        store: &impl Tasks,
        began: BTreeMap<Subtask, At>,
        events: &[(&Task, &Event)],
        conversation: Option<&str>,
    ) -> Result<WorkedOn, StoreError> {
        let mut worked = WorkedOn {
            rows: began,
            next: None,
        };
        for (task, event) in events {
            let Ok(id) = task.id.parse() else {
                continue;
            };
            let named = |row: &String| Subtask {
                task: TaskId::clone(&id),
                row: row.clone(),
            };
            let leaves = match &event.body {
                Body::Taken(taken) => taken.leaves.as_ref().zip(Some(&taken.row)),
                Body::WentBack(back) => Some((&back.leaves, &back.row)),
                _ => None,
            };
            if let Some((left, row)) = leaves
                && Some(left.as_str()) == conversation
            {
                let row = named(row);
                if WorkedOn::is_ahead(store, (task, event), &row)? {
                    worked.next = Some(TookRow { row, at: event.at });
                }
                continue;
            }
            let rows: Vec<String> = match &event.body {
                Body::Taken(_) if worked.next.is_some() => continue,
                Body::Taken(taken) => vec![taken.row.clone()],
                Body::WentBack(_) => continue,
                Body::Left(left) => {
                    let row = named(&left.row);
                    worked.next.take_if(|next| next.row == row);
                    worked.rows.remove(&row);
                    continue;
                }
                _ => WorkedOn::rows_of(task, event),
            };
            for row in &rows {
                worked.rows.insert(named(row), event.at);
            }
        }
        Ok(worked)
    }

    /// Whether `row`, which the member that wrote `event` of `task` left its conversation for, is not over by its plan, and
    /// is that member's by the same take still: others end a row too, and take one back.
    fn is_ahead(
        store: &impl Tasks,
        (task, event): (&Task, &Event),
        row: &Subtask,
    ) -> Result<bool, StoreError> {
        let plan = store.plan(&task.id)?;
        let Some(planned) = plan.open_row(&row.row) else {
            return Ok(false);
        };
        let own = task.names.get(task.member_id(&event.session));
        let take = task.take_of(&planned);
        Ok(take.is_some_and(|take| own == Some(&take.name) && take.at <= event.at))
    }

    /// The rows of `task` that a member worked on where the log has `event` of it, a take and a let-go aside. Its verdict on
    /// its own request is the last that it writes of a round of mending.
    fn rows_of(task: &Task, event: &Event) -> Vec<String> {
        match &event.body {
            Body::Finished(finished) => vec![finished.row.clone()],
            Body::LookLater(later) => vec![later.row.clone()],
            Body::PrRow(row) => {
                iter::once(&row.row).chain(&row.beside).cloned().collect()
            }
            Body::PrLinked(linked) => {
                let pr = linked.url.of(task).first();
                task.rows_of(&*pr, Of::Any).to_vec()
            }
            Body::Verdict(verdict) => match verdict.subject.of(task).link() {
                // The review that who wrote a change gives on it from a conversation of its own is no work on the row.
                Some(pr)
                    if verdict.act != Some(VerdictAct::Review)
                        && WorkedOn::is_own(task, event, pr) =>
                {
                    task.rows_of(pr, Of::Any).to_vec()
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// Whether whoever wrote `event` of `task` is the author of `pr`.
    fn is_own(task: &Task, event: &Event, pr: &PullRequestRef) -> bool {
        task.self_reviewer(pr) == Some(task.member_id(&event.session))
    }

    /// The piece that `session` took last before its conversation began, where nothing in the log of `tasks` says that it went
    /// on with it before: the conversation began with it.
    fn began_with(
        tasks: &[Arc<Task>],
        session: &str,
        since: At,
    ) -> BTreeMap<Subtask, At> {
        let last = tasks.iter().filter_map(|task| {
            let own = task.names.get(task.member_id(session))?;
            let takes = task.row_takes.values();
            let own = takes.filter(|take| take.name == *own && take.at <= since);
            Some((own.map(|take| take.at).max()?, task))
        });
        let Some((_, task)) = last.max_by_key(|(at, _)| *at) else {
            return BTreeMap::new();
        };
        let Ok(id) = task.id.parse::<TaskId>() else {
            return BTreeMap::new();
        };
        let own = task
            .events
            .iter()
            .rev()
            .filter(|event| event.at <= since && event.session == session);
        let mut after: Vec<&Event> = Vec::new();
        for event in own {
            after.push(event);
            if matches!(&event.body, Body::Taken(taken) if taken.said.joins.is_none()) {
                break;
            }
        }
        let mut piece: Vec<&String> = Vec::new();
        for event in after.into_iter().rev() {
            match &event.body {
                Body::Taken(taken) => match &taken.said.joins {
                    Some(row) if !piece.contains(&row) => {}
                    _ => piece.push(&taken.row),
                },
                Body::Left(left) => piece.retain(|row| **row != left.row),
                Body::Summed(summed) if piece.contains(&&summed.row) => piece.clear(),
                _ => {
                    let rows = WorkedOn::rows_of(task, event);
                    if rows.iter().any(|row| piece.contains(&row)) {
                        piece.clear();
                    }
                }
            }
        }
        let rows = piece.into_iter().map(|row| {
            let row = Subtask {
                task: id.clone(),
                row: row.clone(),
            };
            (row, since)
        });
        rows.collect()
    }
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

    /// The conversation that `member`, who did what `worked` tells in it, leaves as it takes `row` again, which it has still. None
    /// where the one that it runs knows the row, or is left for another.
    pub(crate) fn goes_back(
        &self,
        (member, worked): (&Member, &WorkedOn),
        row: &Subtask,
    ) -> Option<String> {
        let comes_back = worked.next.is_none()
            && self.begins((member, &worked.rows), row) == Begins::Anew;
        let left = self.running(&member.session).filter(|_| comes_back)?;
        Some(left.to_owned())
    }

    /// Goes through what the events of `tasks` tell of each of them since its conversation began, of `one` alone where that
    /// names a session: `tells` says of which session an event tells, and what.
    fn told<'t, T>(
        &self,
        (tasks, one): (&'t [Arc<Task>], Option<&str>),
        tells: impl Fn(&'t Task, &'t Event) -> Option<(&'t str, T)>,
        mut each: impl FnMut(&'t str, T),
    ) {
        let mut since = self.since();
        since.retain(|session, _| one.is_none_or(|one| one == *session));
        let Some(oldest) = since.values().min() else {
            return;
        };
        for task in tasks {
            for event in task
                .events
                .iter()
                .rev()
                .take_while(|event| event.at > *oldest)
            {
                if let Some((session, told)) = tells(task, event)
                    && since.get(session).is_some_and(|since| event.at > *since)
                {
                    each(session, told);
                }
            }
        }
    }

    /// What each of them did for rows since its conversation began, by session, as `tasks` tell; of `one` alone, where that
    /// names a session. `store` has their plans.
    pub(crate) fn worked_in(
        &self,
        store: &impl Tasks,
        tasks: &[Arc<Task>],
        one: Option<&str>,
    ) -> Result<BTreeMap<String, WorkedOn>, StoreError> {
        let mut own: BTreeMap<&str, Vec<(&Task, &Event)>> = BTreeMap::new();
        self.told(
            (tasks, one),
            |task, event| Some((event.session.as_str(), (task, event))),
            |session, told| own.entry(session).or_default().push(told),
        );
        let mut since = self.since();
        since.retain(|session, _| one.is_none_or(|one| one == *session));
        let worked = since.into_iter().map(|(session, since)| {
            let mut events = own.remove(session).unwrap_or_default();
            // The newest first within a task: turned round, those of one moment stand as the log has them.
            events.reverse();
            events.sort_by_key(|(_, event)| event.at);
            let began = WorkedOn::began_with(tasks, session, since);
            let worked = WorkedOn::of(store, began, &events, self.running(session))?;
            Ok((session.to_owned(), worked))
        });
        worked.collect()
    }

    /// The next piece of each of them that took one and leaves its conversation for it, by session; of `one` alone, where that
    /// names a session.
    pub fn due(
        &self,
        store: &ReadStore,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, TookRow>, CompanyError> {
        let tasks = store.tasks()?.tasks;
        let worked = self.worked_in(store, &tasks, one)?.into_iter();
        let took = worked.filter_map(|(session, worked)| Some((session, worked.next?)));
        Ok(took.collect())
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The rows that members took and that their chats go on with in the conversations of those, once the turn is over, as
    /// [`FreshStart::due`] finds them; of `one` alone, where that names a session.
    pub fn due_fresh(
        &self,
        roster: &Roster,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, TookRow>, CompanyError> {
        let exchanges = Exchanges::of(self.build)?;
        let fresh = FreshStart {
            roster,
            exchanges: exchanges.as_ref(),
        };
        fresh.due(self.store.as_ref(), one)
    }

    /// The row that `session` took and that its chat goes on with so; none for one whose conversation is not exchanged.
    pub fn row_ahead(&self, session: &str) -> Result<Option<Subtask>, CompanyError> {
        let roster = self.store.as_ref().roster()?;
        let took = self.due_fresh(&roster, Some(session))?.remove(session);
        Ok(took.map(|took| took.row))
    }
}
