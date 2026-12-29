//! Members whose memory still holds work that is over, a row they ended or as many reviews as the company says, and team
//! leads whose conversation grew too long: each begins an empty conversation before it takes something new.

use std::{
    collections::BTreeMap,
    fmt,
    fs,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
};

use co_core::{
    At,
    Body,
    Event,
    ForWhom,
    Left,
    MANAGER,
    PullRequestRef,
    TEAM_LEAD,
    daemon::Route,
};
use co_messages::messages::{
    left_open::LeftOpen,
    record::MessageId,
};
use co_store::{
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
        Task,
        Tasks as _,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    company::{
        Company,
        CompanyError,
        Named as _,
    },
    fresh_reviews::{
        FreshLeads,
        FreshReviews,
        LastCall,
    },
    holds::TellsStages,
    last_row::{
        Board,
        Crew,
        Open,
    },
};

/// A row that a member finished or let go of. One that its lead gave up is not the lead's own work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndedRow {
    /// The id of its task.
    pub task: String,
    /// The row's id.
    pub row: String,
    /// When.
    pub at: At,
}

impl fmt::Display for EndedRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "row `{}` of {}", self.row, self.task)
    }
}

impl EndedRow {
    /// The row of `task` that `event` ends, and the session whose work on it is over: whoever took it last, whoever
    /// writes that it is done. None where the event ends none, and for a row let go before anything was written for it:
    /// that leaves nothing to forget.
    fn of<'t>(task: &'t Task, event: &'t Event) -> Option<(&'t str, EndedRow)> {
        let (session, row) = match &event.body {
            Body::Finished(finished) if finished.dropped.is_none() => {
                (task.ended_for(event, &finished.row), &finished.row)
            }
            Body::Left(left) if EndedRow::begun(task, event, left) => {
                (event.session.as_str(), &left.row)
            }
            _ => return None,
        };
        let ended = EndedRow {
            task: task.id.clone(),
            row: row.clone(),
            at: event.at,
        };
        Some((session, ended))
    }

    /// Whether the member that wrote `left` with `event` wrote something for the row since it took it: a branch, or a
    /// request that it named the row for.
    fn begun(task: &Task, event: &Event, left: &Left) -> bool {
        let before = task.events.iter().rev().skip_while(|one| one.at > event.at);
        let own = before.filter(|one| one.session == event.session);
        let since = own.take_while(
            |one| !matches!(&one.body, Body::Taken(taken) if taken.row == left.row),
        );
        let named = |one: &Arc<Event>| match &one.body {
            Body::PrRow(named) => {
                named.row == left.row || named.beside.contains(&left.row)
            }
            _ => false,
        };
        left.branch.is_some() || since.into_iter().any(named)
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
    /// It ended a row of its own.
    Row(EndedRow),
    /// It judged as many requests as the company says.
    Reviews(Reviewed),
    /// It has nothing to go on with.
    Rested(Rested),
    /// It leads, and each call reads too much.
    Long(Long),
}

impl Over {
    /// When that was.
    pub fn at(&self) -> At {
        match self {
            Over::Row(ended) => ended.at,
            Over::Reviews(reviewed) => reviewed.at,
            // Its note has to know all it wrote in the conversation.
            Over::Rested(rested) => rested.since,
            Over::Long(long) => long.since,
        }
    }
}

impl fmt::Display for Over {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Over::Row(ended) => write!(f, "ended {ended}"),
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
        if task.self_reviewer(pr) == Some(task.member_id(&event.session)) {
            return;
        }
        let last = self.0.entry(pr).or_insert((task, event));
        if last.1.at < event.at {
            *last = (task, event);
        }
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

/// The file in a member's work folder where it writes what its next conversation has to know.
const NOTE: &str = "next.md";

/// A member's note for its next conversation, which knows nothing but that and its card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandOver(pub PathBuf);

impl HandOver {
    /// The note of `member`, whose folder is one of `work`.
    pub fn of(work: &Path, member: &str) -> HandOver {
        HandOver(work.join(member).join(NOTE))
    }

    /// When it was written; none where it says nothing.
    pub fn written(&self) -> Option<Timestamp> {
        let note = fs::metadata(&self.0).ok().filter(|note| note.len() > 0)?;
        Timestamp::try_from(note.modified().ok()?).ok()
    }

    /// Whether it says something and was written after `at`.
    pub fn written_since(&self, at: At) -> bool {
        self.written().is_some_and(|written| written > at.into())
    }
}

/// A member whose memory nothing needs any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    /// What it did in its conversation, which is over.
    pub over: Over,
    /// When it last wrote to a task's log, that included: an older note says nothing of it.
    pub wrote: At,
    /// Its note.
    pub note: HandOver,
    /// The messages it read since it wrote that: the note says nothing of them.
    pub read: Vec<MessageId>,
    /// What it left open by message.
    pub left_open: LeftOpen,
}

impl Due {
    /// Whether its note is newer than all it wrote to a task's log, so that it can begin anew. A team lead writes none.
    pub fn noted(&self) -> bool {
        matches!(self.over, Over::Long(_)) || self.note.written_since(self.wrote)
    }

    /// Whether it begins anew now: one at rest only once the cache holds its conversation no more.
    pub fn clears(&self) -> bool {
        let cached = matches!(self.over, Over::Rested(Rested { cold: false, .. }));
        self.noted() && !cached
    }

    /// The same, knowing what the member left open by message; none while it is in the middle of a review, which it knows
    /// from this conversation alone. A row's end and the latest number of reviews wait for none.
    pub fn leaving(self, left_open: LeftOpen) -> Option<Due> {
        let reviews = matches!(
            self.over,
            Over::Reviews(Reviewed { full: false, .. }) | Over::Long(_)
        );
        (!(reviews && left_open.reviews)).then_some(Due { left_open, ..self })
    }

    /// What tells the member to write its note; none for a team lead, who writes none. One that only reviewed writes no
    /// account of that: the change, its task and the decisions come with each review.
    pub fn asks_note(&self) -> Option<String> {
        let (over, note) = (&self.over, self.note.0.display());
        let rows = "your open rows with their next step, and each open request with its link and what is left on it. Keep \
                    it under 9 KB, so that one read shows it whole.";
        let (next, holds) = match self.over {
            Over::Row(_) => (
                "so your next work begins in an empty conversation: `co` offers you nothing before, and clears this one",
                rows,
            ),
            Over::Rested(_) => (
                "and this conversation is long. Where the cache holds it no more when your next work comes, that begins in \
                 an empty one: `co` clears this one",
                rows,
            ),
            Over::Reviews(_) => (
                "so your next review begins in an empty conversation: `co` clears this one",
                "and your open rows with their next step. Write nothing about the reviews: what the next one needs comes \
                 with it. Keep it under 3 KB.",
            ),
            Over::Long(_) => return None,
        };
        Some(format!(
            "You {over}, {next} by itself once your note stands. Write {note} anew: the next conversation knows that file \
             and your card, nothing else. Into it go your standing duties, every limit you were given, by whom and until \
             when, such as a folder that stays closed, what you promised and to whom, {holds} The note is a plain file: \
             of a finding told by message alone it names the message's id, never the finding: `co msg show <id>` prints \
             it. Then end your turn."
        ))
    }

    /// What it says of the messages that its note does not know.
    fn missed(&self) -> String {
        if self.read.is_empty() {
            return String::new();
        }
        let read: Vec<String> = self.read.iter().map(MessageId::to_string).collect();
        format!(
            " It says nothing of {}, which you read after you wrote it: `co msg show <id>` prints each.",
            read.join(", ")
        )
    }

    /// What the empty conversation reads first.
    pub fn begins(&self) -> String {
        let (over, note) = (&self.over, self.note.0.display());
        if let Over::Long(_) = over {
            return format!(
                "This conversation is new: you {over} in the last one, whose memory is gone. Go on from the overview that \
                 came as it started; `co staff overview` prints it anew.{}",
                self.left_open
            );
        }
        format!(
            "This conversation is new: you {over} in the last one, whose memory is gone. Read {note} first, \
             which you wrote for yourself there, with the Read tool, since `cat` cuts a long file, and go on from \
             it.{}{}",
            self.missed(),
            self.left_open
        )
    }
}

impl FreshLeads {
    /// `member` with the conversation that it runs since `since`, whose last call was `last`; none for one that is no team
    /// lead, and while the conversation is short. `work` holds the members' folders.
    pub fn due(
        self,
        member: &Member,
        since: At,
        last: LastCall,
        work: &Path,
    ) -> Option<Due> {
        let tokens = last.tokens;
        (member.role == TEAM_LEAD && tokens > self.over).then(|| Due {
            over: Over::Long(Long { since, tokens }),
            wrote: since,
            note: HandOver::of(work, &member.name),
            read: Vec::new(),
            left_open: LeftOpen::default(),
        })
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

/// Who tells what the tasks' logs alone do not.
#[derive(Clone, Copy)]
pub struct Tells<'a> {
    /// The questions that rows wait for.
    pub questions: &'a dyn TellsQuestions,
    /// How far the rows are.
    pub stages: &'a dyn TellsStages,
}

/// Whose sessions begin an empty conversation once a row of their own has ended, or they gave enough reviews.
#[derive(Clone, Copy)]
pub struct FreshStart<'a> {
    /// Whom the company names for it.
    pub served: &'a ForWhom,
    /// The staff.
    pub roster: &'a Roster,
    /// For whom reviews end a conversation too, and how many; for nobody where the company does not say.
    pub reviews: Option<&'a FreshReviews>,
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

    /// The row that each of them ended last since its conversation began, by session, as `tasks` tell; of
    /// `one` alone, where that names a session.
    pub(crate) fn ended_in(
        &self,
        tasks: &[Arc<Task>],
        one: Option<&str>,
    ) -> BTreeMap<String, EndedRow> {
        let mut awaiting: BTreeMap<String, EndedRow> = BTreeMap::new();
        self.told((tasks, one), EndedRow::of, |session, ended| match awaiting
            .get_mut(session)
        {
            Some(last) if last.at >= ended.at => {}
            Some(last) => *last = ended,
            None => {
                awaiting.insert(session.to_owned(), ended);
            }
        });
        awaiting
    }

    /// The same, as the logs of `store`'s tasks tell.
    fn ended(
        &self,
        store: &ReadStore,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, EndedRow>, StoreError> {
        Ok(self.ended_in(&store.tasks()?.tasks, one))
    }

    /// Those whose conversation is over, by session, and by what: the row they ended last, or enough reviews; of
    /// `one` alone, where that names a session.
    fn over(
        &self,
        store: &ReadStore,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, Over>, StoreError> {
        let rows = self.ended(store, one)?.into_iter();
        let mut over: BTreeMap<String, Over> = rows
            .map(|(session, ended)| (session, Over::Row(ended)))
            .collect();
        let Some(rule) = self.reviews else {
            return Ok(over);
        };
        let listing = store.tasks()?;
        let mut judged: BTreeMap<&str, Judged<'_>> = BTreeMap::new();
        self.told(
            (&listing.tasks, one),
            |task, event| Some((event.session.as_str(), (task, event))),
            |session, (task, event)| judged.entry(session).or_default().take(task, event),
        );
        for (session, judged) in judged {
            let named = self
                .roster
                .by_session(session)
                .is_some_and(|member| rule.members.serves(&member.name, &member.role));
            if named
                && !over.contains_key(session)
                && let Some(reviews) = judged.over(rule)
            {
                over.insert(session.to_owned(), reviews);
            }
        }
        Ok(over)
    }

    /// The members that begin an empty conversation before anything new, by session, each with the row it ended last:
    /// those alone that [`FreshStart::due`] begins one for. Of `one` alone, where that names a session.
    pub fn awaiting(
        &self,
        store: &ReadStore,
        tells: Tells<'_>,
        allowance: u8,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, EndedRow>, CompanyError> {
        let ended = self.ended(store, one)?.into_iter();
        let over = ended
            .map(|(session, row)| (session, Over::Row(row)))
            .collect();
        let unneeded = self.unneeded(store, over, tells, allowance)?.into_iter();
        let rows = unneeded.filter_map(|(session, (over, _))| match over {
            Over::Row(row) => Some((session, row)),
            Over::Reviews(_) | Over::Rested(_) | Over::Long(_) => None,
        });
        Ok(rows.collect())
    }

    /// The members whose conversation is over and whose memory nothing needs any more, each with its note; of `one` alone,
    /// where that names a session. `allowance` is what a member may hold, and `work` holds the members' folders.
    pub fn due(
        &self,
        store: &ReadStore,
        tells: Tells<'_>,
        (allowance, one): (u8, Option<&str>),
        work: &Path,
    ) -> Result<BTreeMap<String, Due>, CompanyError> {
        let over = self.over(store, one)?;
        let unneeded = self.unneeded(store, over, tells, allowance)?;
        Ok(self.with_notes(unneeded, work))
    }

    /// Each of `unneeded` with its note below `work`.
    fn with_notes(
        &self,
        unneeded: BTreeMap<String, (Over, At)>,
        work: &Path,
    ) -> BTreeMap<String, Due> {
        let due = unneeded.into_iter().filter_map(|(session, (over, wrote))| {
            let due = Due {
                over,
                wrote,
                note: HandOver::of(work, &self.roster.by_session(&session)?.name),
                read: Vec::new(),
                left_open: LeftOpen::default(),
            };
            Some((session, due))
        });
        due.collect()
    }

    /// Those of `over` whose memory nothing needs any more, each with when it last wrote to a task's log: none that
    /// still writes a row which it can work on now, or could without a hold of the owner's. At a row's end that is one
    /// it took in the same conversation; reviews and a rest end none in the middle of any row. What waits for others needs
    /// no memory. `tells` says what rows wait for and how far they are: a question it does not know would pass
    /// for a wait, and a half-written row for nothing to remember.
    fn unneeded(
        &self,
        store: &ReadStore,
        over: BTreeMap<String, Over>,
        tells: Tells<'_>,
        allowance: u8,
    ) -> Result<BTreeMap<String, (Over, At)>, CompanyError> {
        if over.is_empty() {
            return Ok(BTreeMap::new());
        }
        let roster = self.roster;
        let plan = |id: &str| store.plan(id);
        let open = Open::of(store)?;
        let told = tells.questions.named_in(store, open.tasks())?;
        let wrote = |session: &str, ended: At| {
            let last = open.tasks().iter().filter_map(|task| {
                let since = task
                    .events
                    .iter()
                    .rev()
                    .take_while(|event| event.at > ended);
                since
                    .map(|event| (event.at, &event.session))
                    .find(|(_, by)| *by == session)
            });
            last.map(|(at, _)| at).max().unwrap_or(ended)
        };
        let over: Vec<_> = over
            .into_iter()
            .map(|(session, over)| (wrote(&session, over.at()), session, over))
            .collect();
        let board = Board::of(Crew::of(roster, allowance), open, plan, &told)?;
        let board = board.told(tells.stages.stages());
        let unneeded = over.into_iter().filter_map(|(wrote, session, over)| {
            let keeps =
                self.keeps_memory(&board, &session, !matches!(over, Over::Row(_)));
            (!keeps).then_some((session, (over, wrote)))
        });
        Ok(unneeded.collect())
    }

    /// Whether `session`, whose conversation ended by an ended row or else (`between_rows`), still writes a row on
    /// `board` (a held one too) that its memory is needed for, or is not running on the roster.
    pub(crate) fn keeps_memory(
        &self,
        board: &Board<'_>,
        session: &str,
        between_rows: bool,
    ) -> bool {
        let Some((member, running)) = self
            .roster
            .by_session(session)
            .zip(self.roster.running.get(session))
        else {
            return true;
        };
        board.now(member).to_start_past_hold().any(|row| {
            let take = board.take(row).filter(|take| take.name == member.name);
            take.is_some_and(|take| take.at > running.since || between_rows)
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The members of `roster` that begin an empty conversation before anything new, as [`FreshStart::awaiting`] finds
    /// them with whom the company names for it; of `one` alone, where that names a session.
    pub fn awaiting_fresh(
        &self,
        roster: &Roster,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, EndedRow>, CompanyError> {
        let (store, allowance) = (self.store.as_ref(), self.config.routing.allowance);
        self.fresh_start(roster, None)
            .awaiting(store, self.tells(), allowance, one)
    }

    /// The members whose memory nothing needs any more, as [`FreshStart::due`] finds them; `one` alone, where that names a
    /// session. `work` holds the members' folders.
    pub fn due_fresh(
        &self,
        roster: &Roster,
        work: &Path,
        one: Option<&str>,
    ) -> Result<BTreeMap<String, Due>, CompanyError> {
        let allowance = self.config.routing.allowance;
        let reviews = FreshReviews::of(self.build)?;
        self.fresh_start(roster, reviews.as_ref()).due(
            self.store.as_ref(),
            self.tells(),
            (allowance, one),
            work,
        )
    }

    /// The member with `session` of `roster`, whose long conversation came to rest, `cold` where the cache holds it no
    /// more; none for one that never begins anew, and while it writes a row it took. `work` holds the members' folders.
    pub fn due_at_rest(
        &self,
        roster: &Roster,
        work: &Path,
        session: &str,
        cold: bool,
    ) -> Result<Option<Due>, CompanyError> {
        let fresh = self.fresh_start(roster, None);
        let Some(since) = fresh.since().get(session).copied() else {
            return Ok(None);
        };
        let over = Over::Rested(Rested { since, cold });
        let over = BTreeMap::from([(session.to_owned(), over)]);
        let (store, allowance) = (self.store.as_ref(), self.config.routing.allowance);
        let unneeded = fresh.unneeded(store, over, self.tells(), allowance)?;
        Ok(fresh.with_notes(unneeded, work).remove(session))
    }

    fn tells(&self) -> Tells<'_> {
        Tells {
            questions: &*self.questions,
            stages: &*self.stages,
        }
    }

    pub(crate) fn fresh_start<'a>(
        &'a self,
        roster: &'a Roster,
        reviews: Option<&'a FreshReviews>,
    ) -> FreshStart<'a> {
        FreshStart {
            served: &self.config.routing.fresh_start,
            roster,
            reviews,
        }
    }
}
