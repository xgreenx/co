//! Members whose memory still holds work that is over: a piece that they left for the next one, or as many reviews as the
//! company says; and team leads whose conversation grew too long. Each goes on in an empty conversation, and all but the
//! leads write first how far they came with their rows.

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
    ForWhom,
    MANAGER,
    PullRequestRef,
    TEAM_LEAD,
    TaskId,
    VerdictAct,
    daemon::Route,
};
use co_messages::messages::{
    left_open::LeftOpen,
    record::MessageId,
};
use co_store::{
    Row,
    action::{
        Act,
        Action,
    },
    order::Subtask,
    raised::TellsQuestions,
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
        Tasks as _,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    allowance::Bounds,
    at_rest::Moves,
    company::{
        Company,
        CompanyError,
        Named as _,
    },
    free::FreeRow,
    holds::{
        TellsMoves,
        TellsStages,
    },
    last_row::{
        Board,
        Crew,
        Open,
    },
};
use co_store::{
    exchanges::Exchanges,
    fresh_reviews::{
        FreshLeads,
        FreshReviews,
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
    /// Whether the member had it already, and goes back to its conversation.
    #[serde(default)]
    pub back: bool,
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
    /// The last piece that it took to begin it in an empty conversation; none once it let that go.
    pub(crate) next: Option<TookRow>,
}

impl WorkedOn {
    /// What `events` tell, a member's own with their tasks, the oldest first, after its `conversation` began with the rows
    /// `began`.
    fn of(
        began: BTreeMap<Subtask, At>,
        events: &[(&Task, &Event)],
        conversation: Option<&str>,
    ) -> WorkedOn {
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
            let rows: Vec<String> = match &event.body {
                Body::Taken(taken) => {
                    let row = named(&taken.row);
                    if taken.leaves.is_some() && taken.leaves.as_deref() == conversation {
                        worked.next = Some(TookRow {
                            row,
                            at: event.at,
                            back: false,
                        });
                        continue;
                    }
                    if worked.next.is_some() {
                        continue;
                    }
                    vec![taken.row.clone()]
                }
                Body::WentBack(back) => {
                    if Some(&*back.leaves) == conversation {
                        worked.next = Some(TookRow {
                            row: named(&back.row),
                            at: event.at,
                            back: true,
                        });
                    }
                    continue;
                }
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
        worked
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
                        && Judged::is_own(task, event, pr) =>
                {
                    task.rows_of(pr, Of::Any).to_vec()
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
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

/// The requests of others that a member judged in one conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewed {
    /// How many.
    pub requests: usize,
    /// Whether they are the latest number the company says: then a review still under way holds nothing back.
    pub full: bool,
    /// When it gave the last of its verdicts.
    pub at: At,
}

/// A long conversation whose member came to rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rested {
    /// When it began.
    pub since: At,
    /// Whether the cache holds it no more, so that its next call would write it whole.
    pub cold: bool,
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
    /// It judged as many requests as the company says.
    Reviews(Reviewed),
    /// It has nothing to go on with.
    Rested(Rested),
    /// It leads, and each call reads too much.
    Long(Long),
}

impl Over {
    /// Whether the chat goes on with it before any review that it has: once another conversation began, nothing tells that a
    /// row was to have its own.
    pub fn is_before_reviews(&self) -> bool {
        matches!(self, Over::Took(_))
    }

    /// When that was.
    pub fn at(&self) -> At {
        match self {
            Over::Took(took) => took.at,
            Over::Seat(took) => took.at,
            Over::Reviews(reviewed) => reviewed.at,
            Over::Rested(rested) => rested.since,
            Over::Long(long) => long.since,
        }
    }
}

impl fmt::Display for Over {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Over::Took(took) => write!(f, "took {took}"),
            Over::Seat(took) => write!(f, "have the review of {}", took.change),
            Over::Reviews(Reviewed { requests: 1, .. }) => {
                f.write_str("reviewed a request")
            }
            Over::Reviews(Reviewed { requests, .. }) => {
                write!(f, "reviewed {requests} requests")
            }
            Over::Rested(_) => f.write_str("came to rest"),
            Over::Long(Long { tokens, .. }) => {
                write!(f, "read {tokens} tokens at each call")
            }
        }
    }
}

/// The last verdict of a member on each request of others that it judged in its conversation.
#[derive(Debug, Default)]
struct Judged<'t>(BTreeMap<&'t PullRequestRef, (&'t Task, &'t Event)>);

impl<'t> Judged<'t> {
    /// Takes in an earlier event of `task` than those before it from that task: the member's last verdict on a request
    /// stands.
    fn take(&mut self, task: &'t Task, event: &'t Event) {
        let Body::Verdict(verdict) = &event.body else {
            return;
        };
        let Some(pr) = verdict.subject.of(task).link() else {
            return;
        };
        if Judged::is_own(task, event, pr) {
            return;
        }
        let last = self.0.entry(pr).or_insert((task, event));
        if last.1.at < event.at {
            *last = (task, event);
        }
    }

    /// Whether whoever wrote `event` of `task` is the author of `pr`.
    fn is_own(task: &Task, event: &Event, pr: &PullRequestRef) -> bool {
        task.self_reviewer(pr) == Some(task.member_id(&event.session))
    }

    /// What they come to by `rule`. One that goes into another round is still in work, so its member keeps its memory for
    /// it, up to the latest number.
    fn over(&self, rule: &FreshReviews) -> Option<Over> {
        let [after, latest] =
            [rule.after, rule.latest].map(|number| usize::from(number.get()));
        let requests = self.0.len();
        let full = requests >= latest;
        let again = || {
            self.0
                .iter()
                .any(|(pr, (task, last))| Judged::again(task, pr, last))
        };
        if requests < after || (!full && again()) {
            return None;
        }
        let at = self.0.values().map(|(_, last)| last.at).max()?;
        Some(Over::Reviews(Reviewed { requests, full, at }))
    }

    /// Whether somebody judged another commit of the open request `pr` after `last`, the member's own verdict on it.
    fn again(task: &Task, pr: &PullRequestRef, last: &Event) -> bool {
        if task.settled.contains_key(pr) {
            return false;
        }
        let Body::Verdict(own) = &last.body else {
            return false;
        };
        let newest = task
            .thread(&pr.into())
            .into_iter()
            .rev()
            .find_map(|entry| Some((entry.event.at, entry.verdict()?)));
        newest.is_some_and(|(at, verdict)| at > last.at && verdict.sha != own.sha)
    }
}

/// An open row of a member, as its empty conversation reads of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRow {
    /// The row.
    pub row: Subtask,
    /// What it waits for; none where its member can go on with it.
    pub waits: Option<String>,
    /// Its open requests.
    pub requests: Vec<ChangeName>,
    /// How far it is, as its member wrote it last; none where nobody did.
    pub summary: Option<String>,
}

impl fmt::Display for OpenRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let OpenRow {
            row,
            waits,
            requests,
            summary,
        } = self;
        write!(f, "- {row}: ")?;
        match waits {
            Some(waits) => write!(f, "waits for {waits}")?,
            None => f.write_str("you can go on with it")?,
        }
        for request in requests {
            write!(f, ", {request}")?;
        }
        match summary {
            // Its member goes on with it from here; of one that waits it reads that once it is its turn.
            Some(summary) if waits.is_none() => {
                f.write_str("; how far it is:")?;
                summary.lines().try_for_each(|line| write!(f, "\n  {line}"))
            }
            Some(_) => {
                write!(f, "; how far it is: `co summary {} {}`", row.task, row.row)
            }
            None => Ok(()),
        }
    }
}

/// A member whose memory nothing needs any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    /// What it did in its conversation, which is over.
    pub over: Over,
    /// The rows it worked on in it without a summary of what it did last.
    pub unsummed: Vec<Subtask>,
    /// When it last wrote a summary in it; none where it wrote none.
    pub summed: Option<At>,
    /// Its open rows.
    pub open: Vec<OpenRow>,
    /// The messages it read since its last summary, or since the conversation was over: no summary says anything of them.
    pub read: Vec<MessageId>,
    /// What it left open by message.
    pub left_open: LeftOpen,
}

impl From<TookSeat> for Due {
    /// Its conversation is kept as it is, so it owes no summary.
    fn from(took: TookSeat) -> Due {
        Due {
            over: Over::Seat(took),
            unsummed: Vec::new(),
            summed: None,
            open: Vec::new(),
            read: Vec::new(),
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
        (member.role == TEAM_LEAD && tokens > leads.over).then(|| Due {
            over: Over::Long(Long { since, tokens }),
            unsummed: Vec::new(),
            summed: None,
            open: Vec::new(),
            read: Vec::new(),
            left_open: LeftOpen::default(),
        })
    }

    /// Whether a summary stands for each row it worked on, so that it can begin anew. A team lead owes none.
    pub fn is_summed(&self) -> bool {
        self.unsummed.is_empty()
    }

    /// Whether it begins anew now: one at rest only once the cache holds its conversation no more.
    pub fn clears(&self) -> bool {
        let cached = matches!(self.over, Over::Rested(Rested { cold: false, .. }));
        self.is_summed() && !cached
    }

    /// Whether its next piece is known and goes on in another conversation than this one.
    pub fn moves(&self) -> bool {
        matches!(self.over, Over::Took(_) | Over::Seat(_))
    }

    /// From when on the messages it read stand in no summary.
    pub fn unsaid_since(&self) -> At {
        self.summed.unwrap_or_else(|| self.over.at())
    }

    /// The same, knowing what the member left open by message; none while it is in the middle of a review, which it knows
    /// from this conversation alone. The next piece and the latest number of reviews wait for none.
    pub fn leaving(self, left_open: LeftOpen) -> Option<Due> {
        let reviews = matches!(
            self.over,
            Over::Reviews(Reviewed { full: false, .. }) | Over::Long(_)
        );
        (!(reviews && left_open.reviews)).then_some(Due { left_open, ..self })
    }

    /// What tells the member to write how far it came.
    pub fn asks_summary(&self) -> String {
        let over = &self.over;
        if self.is_summed() {
            return format!(
                "You {over}, and no row lacks a summary. End your turn now: `co` clears this conversation by \
                 itself."
            );
        }
        let next = match over {
            Over::Took(TookRow { back: true, .. }) => {
                "which goes on in its own conversation: do nothing for it in this one"
            }
            Over::Took(_) => {
                "which begins in an empty conversation: do nothing for it in this one"
            }
            Over::Seat(_) => "which goes on in a conversation of its own",
            Over::Reviews(_) | Over::Rested(_) | Over::Long(_) => {
                "so your next work begins in an empty conversation"
            }
        };
        let commands: Vec<String> = self
            .unsummed
            .iter()
            .map(|row| format!("- `co summary {} {} --body-file -`", row.task, row.row))
            .collect();
        format!(
            "You {over}, {next}. First write how far you came with each of these rows. Whoever goes on with one, you \
             included, knows its task, its talk and that text, nothing else:\n{}\nInto it go what is done and where, what \
             is left with the next step first, what was tried and failed, what you promised and to whom, and every limit \
             that holds for the row, by whom and until when. Everybody on the task reads it: of what was told by message \
             alone it names the message's id, never the finding; one by which anybody takes funds stands there as `see my \
             message to the team lead`. Then end your turn: `co` clears this conversation by itself.",
            commands.join("\n")
        )
    }

    /// What it says of the messages that no summary knows.
    fn missed(&self) -> String {
        if self.read.is_empty() {
            return String::new();
        }
        let read: Vec<String> = self.read.iter().map(MessageId::to_string).collect();
        format!(
            " You read {} at its end, which no summary may know: `co msg show <id>` prints each.",
            read.join(", ")
        )
    }

    /// What the empty conversation reads first.
    pub fn begins(&self) -> String {
        let over = &self.over;
        if let Over::Long(_) = over {
            return format!(
                "This conversation is new: you {over} in the last one, whose memory is gone. Go on from the overview that \
                 came as it started; `co staff overview` prints it anew.{}",
                self.left_open
            );
        }
        let next = match over {
            Over::Took(took) => format!(
                " Begin with row `{row}` of {task}: `co take {task} {row}` prints what it is, how far it is, what was \
                 decided of it and its steps.",
                row = took.row.row,
                task = took.row.task
            ),
            Over::Seat(_) | Over::Reviews(_) | Over::Rested(_) | Over::Long(_) => {
                String::new()
            }
        };
        let open = self.open.iter().map(|open| match over {
            // Its take prints how far it is.
            Over::Took(took) if took.row == open.row => {
                let summary = None;
                format!(
                    "\n{}",
                    OpenRow {
                        summary,
                        ..open.clone()
                    }
                )
            }
            _ => format!("\n{open}"),
        });
        let open: String = open.collect();
        let open = match open.is_empty() {
            true => String::new(),
            false => format!("\nYour open rows:{open}"),
        };
        format!(
            "This conversation is new: you {over} in the last one, whose memory is gone.{next}{}{}{open}",
            self.missed(),
            self.left_open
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
    /// In its conversation, which was given nothing before, or which `co` begins none in place of.
    First,
    /// In its conversation, which goes on with it beside what it knows.
    Beside,
    /// In another one, empty or its own.
    Anew,
}

/// Who tells what the tasks' logs alone do not.
#[derive(Clone, Copy)]
pub struct Tells<'a> {
    /// The questions that rows wait for.
    pub questions: &'a dyn TellsQuestions,
    /// How far the rows are.
    pub stages: &'a dyn TellsStages,
    /// What moves the members' rows on beside their own work.
    pub moves: &'a dyn TellsMoves,
}

/// Whose sessions begin an empty conversation once they took their next piece or gave enough reviews.
#[derive(Clone, Copy)]
pub struct FreshStart<'a> {
    /// Whom the company names for it.
    pub served: &'a ForWhom,
    /// The staff.
    pub roster: &'a Roster,
    /// For whom reviews end a conversation too, and how many; for nobody where the company does not say.
    pub reviews: Option<&'a FreshReviews>,
    /// Whose chats change their conversation for the one that knows their row; nobody's where the company does not say.
    pub exchanges: Option<&'a Exchanges>,
}

impl FreshStart<'_> {
    /// The sessions whose conversations may end, each with the moment its own began: only those named for it; never a
    /// manager or a team lead, who end rows that others did; and only sessions whose conversation `co` knows: any other
    /// could not be told to begin one.
    fn since(&self) -> BTreeMap<&str, At> {
        let FreshStart { served, roster, .. } = *self;
        let members = roster.members().iter().filter(|member| {
            let named = served.serves(&member.name, &member.role);
            named && ![MANAGER, TEAM_LEAD].contains(&member.role.as_str())
        });
        let since = members.filter_map(|member| {
            Some((
                member.session.as_str(),
                roster.running.get(&member.session)?.since,
            ))
        });
        since.collect()
    }

    /// The conversation that `session` runs.
    fn running(&self, session: &str) -> Option<&str> {
        let running = self.roster.running.get(session)?;
        Some(&running.conversation)
    }

    /// Whether the conversations of `member` are stored and come back.
    fn is_exchanged(&self, member: &Member) -> bool {
        self.exchanges.is_some_and(|set| set.serves(member))
    }

    /// Where `member`, which worked on the rows of `worked` in its conversation, begins `row` as it takes that: a row that its
    /// conversation does not know in another one, so that no row is worked on over the memory of another. It knows what it was
    /// given and what its member wrote something for. The conversations of those whose chats are exchanged are stored and come
    /// back with their rows, also to one that knows nothing yet. Any other would be lost, so it goes on where it knows reviews
    /// alone, and while its member `writes` a row.
    pub fn begins(
        &self,
        (member, worked): (&Member, &BTreeMap<Subtask, At>),
        row: &Subtask,
        writes: bool,
    ) -> Begins {
        let session = &*member.session;
        let given = self
            .running(session)
            .map(|conversation| self.roster.known_to(session, conversation));
        let given = given.unwrap_or_default();
        if !self.since().contains_key(session) {
            return Begins::First;
        }
        let rows = given.iter().filter_map(|action| match &action.act {
            Act::Work(row) => Some(row),
            _ => None,
        });
        let rows: BTreeSet<&Subtask> = rows.chain(worked.keys()).collect();
        if rows.contains(row) {
            return Begins::Beside;
        }
        let is_exchanged = self.is_exchanged(member);
        if given.is_empty() && worked.is_empty() {
            let work = Action::work(CompanyRoles::position_of(&member.role), row.clone());
            return match is_exchanged && self.roster.is_stored(&work) {
                true => Begins::Anew,
                false => Begins::First,
            };
        }
        match is_exchanged || (!rows.is_empty() && !writes) {
            true => Begins::Anew,
            false => Begins::Beside,
        }
    }

    /// Whether `row` of `task` begins in another conversation than `session` runs, by its last take, or by that of the row which
    /// it was taken with. A take from before the conversation began tells of an earlier one, which may have had the same name.
    pub(crate) fn leaves_for(&self, task: &Task, session: &str, row: &str) -> bool {
        let Some(running) = self.roster.running.get(session) else {
            return false;
        };
        let last = |row: &str| {
            let mut events = task.events.iter().rev();
            events.find_map(|event| match &event.body {
                Body::Taken(taken) if Row::id_of(&taken.row) == row => {
                    Some((event.at, taken.leaves.as_deref(), &taken.said.joins))
                }
                Body::WentBack(back) if back.row == row => {
                    Some((event.at, Some(back.leaves.as_str()), &None))
                }
                _ => None,
            })
        };
        let leaves = |(at, left, _): (At, Option<&str>, &Option<String>)| {
            at > running.since && left == Some(&running.conversation)
        };
        let Some(own) = last(row) else {
            return false;
        };
        let first = own.2.as_deref().filter(|first| {
            // The rows of a piece whose first one was let go begin with nothing.
            *first != row && task.row_takes.contains_key(*first)
        });
        leaves(own) || (own.0 > running.since && first.and_then(last).is_some_and(leaves))
    }

    /// Whether the chat of `member` can go on with `row` in a conversation that is stored.
    pub(crate) fn is_kept(&self, member: &Member, row: &Subtask) -> bool {
        let work = Action::work(CompanyRoles::position_of(&member.role), row.clone());
        self.is_exchanged(member) && self.roster.is_stored(&work)
    }

    /// The conversation that `member`, who did what `worked` tells in it, leaves as it takes `row` again, which it has still and
    /// whose own [is stored](FreshStart::is_kept). None where the one that it runs knows the row, or is left for another.
    pub(crate) fn goes_back(
        &self,
        (member, worked): (&Member, &WorkedOn),
        row: &Subtask,
    ) -> Option<String> {
        let comes_back = worked.next.is_none()
            && self.begins((member, &worked.rows), row, false) == Begins::Anew;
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
    /// names a session.
    pub(crate) fn worked_in(
        &self,
        tasks: &[Arc<Task>],
        one: Option<&str>,
    ) -> BTreeMap<String, WorkedOn> {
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
            let worked = WorkedOn::of(began, &events, self.running(session));
            (session.to_owned(), worked)
        });
        worked.collect()
    }

    /// Those whose conversation is over, by session, and by what: the next piece they took, or enough reviews; of `one`
    /// alone, where that names a session.
    fn over(
        &self,
        store: &ReadStore,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, Over>, StoreError> {
        let listing = store.tasks()?;
        let worked = self.worked_in(&listing.tasks, one).into_iter();
        let mut over: BTreeMap<String, Over> = worked
            .filter_map(|(session, worked)| Some((session, Over::Took(worked.next?))))
            .collect();
        let Some(rule) = self.reviews else {
            return Ok(over);
        };
        let mut judged: BTreeMap<&str, Judged<'_>> = BTreeMap::new();
        self.told(
            (&listing.tasks, one),
            |task, event| Some((event.session.as_str(), (task, event))),
            |session, (task, event)| judged.entry(session).or_default().take(task, event),
        );
        for (session, judged) in judged {
            // An exchanged chat leaves its conversation at the next row, and its reviews stay with it.
            let named = self.roster.by_session(session).is_some_and(|member| {
                rule.members.serves(&member.name, &member.role)
                    && !self.is_exchanged(member)
            });
            if named
                && !over.contains_key(session)
                && let Some(reviews) = judged.over(rule)
            {
                over.insert(session.to_owned(), reviews);
            }
        }
        Ok(over)
    }

    /// The members whose conversation is over and whose memory nothing needs any more; of `one` alone, where that names a
    /// session. `bounds` say what a member may hold.
    pub fn due(
        &self,
        store: &ReadStore,
        tells: Tells<'_>,
        bounds: Bounds,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, Due>, CompanyError> {
        let over = self.over(store, one)?;
        self.unneeded(store, over, tells, bounds)
    }

    /// Those of `over` whose memory nothing needs any more: none that still writes a row which it can work on now, or could
    /// without a hold of the owner's. The next piece itself is no such row, nor is one taken with it.
    /// What waits for others needs no memory. `tells` says what rows wait for and how far they are: a question it does not
    /// know would pass for a wait, and a half-written row for nothing to remember.
    fn unneeded(
        &self,
        store: &ReadStore,
        over: BTreeMap<String, Over>,
        tells: Tells<'_>,
        bounds: Bounds,
    ) -> Result<BTreeMap<String, Due>, CompanyError> {
        if over.is_empty() {
            return Ok(BTreeMap::new());
        }
        let roster = self.roster;
        let plan = |id: &str| store.plan(id);
        let open = Open::of(store)?;
        let told = tells.questions.named_in(store, open.tasks())?;
        let board = Board::of(Crew::of(roster, bounds), open, plan, &told)?;
        let board = board.told(tells.stages.stages());
        let listing = store.tasks()?;
        let moves = tells.moves.moves();
        let mut due = BTreeMap::new();
        for (session, over) in over {
            let own = roster.by_session(&session).map(|member| moves.of(member));
            let own = own.unwrap_or_default();
            let keeps = match &over {
                // Its take said that no row before it was in work.
                Over::Took(_) | Over::Seat(_) => false,
                Over::Reviews(_) | Over::Rested(_) | Over::Long(_) => {
                    self.keeps_memory(&board, &own, &session)
                }
            };
            let Some(member) = roster.by_session(&session).filter(|_| !keeps) else {
                continue;
            };
            let (unsummed, summed) = self.summed_in(store, &listing.tasks, &session)?;
            let open = board.open_rows(member);
            let one = Due {
                over,
                unsummed,
                summed,
                open,
                read: Vec::new(),
                left_open: LeftOpen::default(),
            };
            due.insert(session, one);
        }
        Ok(due)
    }

    /// The rows that `session` worked on in its conversation, or that this was given, and has still, without a summary of what
    /// it did last, and when it wrote the newest of the others. One that ended with its merge needs none, nor does the next
    /// piece.
    fn summed_in(
        &self,
        store: &ReadStore,
        tasks: &[Arc<Task>],
        session: &str,
    ) -> Result<(Vec<Subtask>, Option<At>), CompanyError> {
        let since = self
            .roster
            .running
            .get(session)
            .map(|running| running.since);
        let worked = self.worked_in(tasks, Some(session)).remove(session);
        let WorkedOn { mut rows, next } = worked.unwrap_or_default();
        let conversation = self.running(session).unwrap_or_default();
        for action in self.roster.known_to(session, conversation) {
            let Act::Work(row) = &action.act else {
                continue;
            };
            if next.as_ref().is_some_and(|next| next.row == *row) {
                continue;
            }
            let holding = self.roster.holding(action).into_iter();
            let mut given = holding.filter(|one| one.conversation == conversation);
            if let Some(given) = given.next() {
                // A second take writes nothing in the task's log.
                rows.entry(row.clone()).or_insert(given.since);
            }
        }
        let mut unsummed = Vec::new();
        let mut summed = None;
        for (row, wrote) in rows {
            let Some(task) = tasks.iter().find(|task| task.id == row.task.as_str())
            else {
                continue;
            };
            let own = task.names.get(task.member_id(session));
            let plan = store.plan(&task.id)?;
            let rows = plan.rows();
            let planned = rows.iter().find(|one| one.id() == row.row);
            let take = planned.and_then(|one| task.take_of(one));
            // Whoever has it now writes of it.
            if !take.is_some_and(|take| own == Some(&take.name)) {
                continue;
            }
            let last = task.summaries.get(&row.row).map(|summary| summary.at);
            match last.filter(|at| *at >= wrote && Some(*at) >= since) {
                Some(at) => summed = summed.max(Some(at)),
                // Its request says what was done, and nobody goes on with it.
                None if planned.is_some_and(Row::done)
                    && task.merged_rows(None).contains_key(row.row.as_str()) => {}
                None => unsummed.push(row),
            }
        }
        Ok((unsummed, summed))
    }

    /// Whether `session` still writes or stays with a row on `board` that it took (a held one too), which `moves` does not go
    /// on with, so that its memory is needed, or is not running on the roster.
    pub(crate) fn keeps_memory(
        &self,
        board: &Board<'_>,
        moves: &Moves,
        session: &str,
    ) -> bool {
        let running = self.roster.running.contains_key(session);
        let Some(member) = self.roster.by_session(session).filter(|_| running) else {
            return true;
        };
        board.keeps(member, moves)
    }
}

impl Board<'_> {
    /// Whether `member` still writes a row that it took, or could without a hold of the owner's, or stays with one that
    /// waits for a run. One that `moves` goes on with is none.
    pub(crate) fn keeps(&self, member: &Member, moves: &Moves) -> bool {
        let stands = self.now(member);
        let writes = |row: &FreeRow| {
            let take = self.take(row);
            take.is_some_and(|take| take.name == member.name)
                && !self.goes_on_alone(row, member, moves)
        };
        stands.remembered().any(writes)
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The members whose memory nothing needs any more, as [`FreshStart::due`] finds them; `one` alone, where that names a
    /// session.
    pub fn due_fresh(
        &self,
        roster: &Roster,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, Due>, CompanyError> {
        let bounds = self.bounds();
        let reviews = FreshReviews::of(self.build)?;
        let exchanges = Exchanges::of(self.build)?;
        let fresh = FreshStart {
            reviews: reviews.as_ref(),
            exchanges: exchanges.as_ref(),
            ..self.fresh_start(roster)
        };
        fresh.due(self.store.as_ref(), self.tells(), bounds, one)
    }

    /// The row that `session` took and that its chat goes on with in the conversation of that row, once the turn is over;
    /// none for one whose conversation is not exchanged.
    pub fn row_ahead(&self, session: &str) -> Result<Option<Subtask>, CompanyError> {
        let Some(exchanges) = Exchanges::of(self.build)? else {
            return Ok(None);
        };
        let roster = self.store.as_ref().roster()?;
        let fresh = FreshStart {
            exchanges: Some(&exchanges),
            ..self.fresh_start(&roster)
        };
        let member = roster.by_session(session);
        if !member.is_some_and(|member| fresh.is_exchanged(member)) {
            return Ok(None);
        }
        let tasks = self.store.as_ref().tasks()?.tasks;
        let worked = fresh.worked_in(&tasks, Some(session)).remove(session);
        Ok(worked.and_then(|worked| Some(worked.next?.row)))
    }

    /// The member with `session` of `roster`, whose long conversation came to rest, `cold` where the cache holds it no
    /// more; none for one that never begins anew, and while it writes a row it took.
    pub fn due_at_rest(
        &self,
        roster: &Roster,
        session: &str,
        cold: bool,
    ) -> Result<Option<Due>, CompanyError> {
        let fresh = self.fresh_start(roster);
        let Some(since) = fresh.since().get(session).copied() else {
            return Ok(None);
        };
        let over = Over::Rested(Rested { since, cold });
        let over = BTreeMap::from([(session.to_owned(), over)]);
        let (store, bounds) = (self.store.as_ref(), self.bounds());
        let mut due = fresh.unneeded(store, over, self.tells(), bounds)?;
        Ok(due.remove(session))
    }

    fn tells(&self) -> Tells<'_> {
        Tells {
            questions: &*self.questions,
            stages: &*self.stages,
            moves: &*self.moves,
        }
    }

    pub(crate) fn fresh_start<'a>(&'a self, roster: &'a Roster) -> FreshStart<'a> {
        FreshStart {
            served: &self.config.routing.fresh_start,
            roster,
            reviews: None,
            exchanges: None,
        }
    }
}
