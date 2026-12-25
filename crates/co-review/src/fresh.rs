//! Members whose memory still holds work that is over, a row they ended or as many reviews as the company says: each
//! begins an empty conversation before it takes something new.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use co_core::daemon::Route;
use co_core::{At, Body, Event, ForWhom, MANAGER, PullRequestRef, Subject, TEAM_LEAD};
use co_messages::messages::left_open::LeftOpen;
use co_messages::messages::record::MessageId;
use co_store::raised::TellsQuestions;
use co_store::roster::Roster;
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Task, TaskFile, Tasks as _};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::company::{Company, CompanyError, Named as _};
use crate::fresh_reviews::FreshReviews;
use crate::last_row::{Board, Crew, Open};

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
    /// The row of `task` that the session of `event` ended with it; none where the event ends none.
    fn of(task: &str, event: &Event) -> Option<EndedRow> {
        let row = match &event.body {
            Body::Finished(finished) if finished.dropped.is_none() => &finished.row,
            Body::Left(left) => &left.row,
            _ => return None,
        };
        Some(EndedRow {
            task: task.to_owned(),
            row: row.clone(),
            at: event.at,
        })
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

/// Why nothing needs the memory of a member's conversation any more. It reads as what the member did in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Over {
    /// It ended a row of its own.
    Row(EndedRow),
    /// It judged as many requests as the company says.
    Reviews(Reviewed),
}

impl Over {
    /// When that was.
    pub fn at(&self) -> At {
        match self {
            Over::Row(ended) => ended.at,
            Over::Reviews(reviewed) => reviewed.at,
        }
    }
}

impl fmt::Display for Over {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Over::Row(ended) => write!(f, "ended {ended}"),
            Over::Reviews(Reviewed { requests: 1, .. }) => f.write_str("reviewed a request"),
            Over::Reviews(Reviewed { requests, .. }) => write!(f, "reviewed {requests} requests"),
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
        let Subject::PullRequest(pr) = &verdict.subject else {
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
        let [after, latest] = [rule.after, rule.latest].map(|number| usize::from(number.get()));
        let requests = self.0.len();
        let full = requests >= latest;
        let again = || self.0.iter().any(|(pr, (task, last))| Judged::again(task, pr, last));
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
    /// Whether its note is newer than all it wrote to a task's log, so that it can begin anew.
    pub fn noted(&self) -> bool {
        self.note.written_since(self.wrote)
    }

    /// The same, knowing what the member left open by message; none while it is in the middle of a review, which it knows
    /// from this conversation alone.
    pub fn leaving(self, left_open: LeftOpen) -> Option<Due> {
        let reviews = matches!(self.over, Over::Reviews(Reviewed { full: false, .. }));
        (!(reviews && left_open.reviews)).then_some(Due { left_open, ..self })
    }

    /// What tells the member to write its note. One that only reviewed writes no account of that: the change, its task and
    /// the decisions come with each review.
    pub fn asks_note(&self) -> String {
        let (over, note) = (&self.over, self.note.0.display());
        let (next, holds) = match self.over {
            Over::Row(_) => (
                "so your next work begins in an empty conversation: `co` offers you nothing before, and clears this one",
                "your open rows with their next step, and each open request with its link and what is left on it. Keep it \
                 under 9 KB, so that one read shows it whole.",
            ),
            Over::Reviews(_) => (
                "so your next review begins in an empty conversation: `co` clears this one",
                "and your open rows with their next step. Write nothing about the reviews: what the next one needs comes \
                 with it. Keep it under 3 KB.",
            ),
        };
        format!(
            "You {over}, {next} by itself once your note stands. Write {note} anew: the next conversation knows that file \
             and your card, nothing else. Into it go your standing duties, every limit you were given, by whom and until \
             when, such as a folder that stays closed, what you promised and to whom, {holds} The note is a plain file: \
             of a finding told by message alone it names the message's id, never the finding: `co msg show <id>` prints \
             it. Then end your turn."
        )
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
        format!(
            "This conversation is new: you {over} in the last one, whose memory is gone. Read {note} first, \
             which you wrote for yourself there, with the Read tool, since `cat` cuts a long file, and go on from \
             it.{}{}",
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
            let named = served.serves(&member.name);
            named && ![MANAGER, TEAM_LEAD].contains(&member.role.as_str())
        });
        let since =
            members.filter_map(|member| Some((member.session.as_str(), roster.running.get(&member.session)?.since)));
        since.collect()
    }

    /// Goes through what each of them wrote to `tasks` since its conversation began.
    fn wrote<'t>(&self, tasks: &'t [Arc<Task>], mut each: impl FnMut(&'t Task, &'t Event)) {
        let since = self.since();
        let Some(oldest) = since.values().min() else {
            return;
        };
        for task in tasks {
            for event in task.events.iter().rev().take_while(|event| event.at > *oldest) {
                if since.get(event.session.as_str()).is_some_and(|since| event.at > *since) {
                    each(task, event);
                }
            }
        }
    }

    /// The members that begin an empty conversation before anything new, by session, each with the row it ended last
    /// since its conversation began, as the logs of `store`'s tasks tell.
    pub fn awaiting(&self, store: &ReadStore) -> Result<BTreeMap<String, EndedRow>, StoreError> {
        let mut awaiting: BTreeMap<String, EndedRow> = BTreeMap::new();
        self.wrote(&store.tasks()?.tasks, |task, event| {
            let Some(ended) = EndedRow::of(&task.id, event) else {
                return;
            };
            match awaiting.get_mut(&event.session) {
                Some(last) if last.at >= ended.at => {}
                Some(last) => *last = ended,
                None => {
                    awaiting.insert(event.session.clone(), ended);
                }
            }
        });
        Ok(awaiting)
    }

    /// Those whose conversation is over, by session, and by what: the row they ended last, or enough reviews.
    fn over(&self, store: &ReadStore) -> Result<BTreeMap<String, Over>, StoreError> {
        let rows = self.awaiting(store)?.into_iter();
        let mut over: BTreeMap<String, Over> = rows.map(|(session, ended)| (session, Over::Row(ended))).collect();
        let Some(rule) = self.reviews else {
            return Ok(over);
        };
        let listing = store.tasks()?;
        let mut judged: BTreeMap<&str, Judged<'_>> = BTreeMap::new();
        self.wrote(&listing.tasks, |task, event| {
            judged.entry(&event.session).or_default().take(task, event);
        });
        for (session, judged) in judged {
            let named = self
                .roster
                .by_session(session)
                .is_some_and(|member| rule.members.serves(&member.name));
            if named
                && !over.contains_key(session)
                && let Some(reviews) = judged.over(rule)
            {
                over.insert(session.to_owned(), reviews);
            }
        }
        Ok(over)
    }

    /// The members whose conversation is over and whose memory nothing needs any more: none that still writes a row which it
    /// can work on now, or could without a hold of the owner's, and has no open request for. At a row's end that is one
    /// it took in the same conversation; reviews end none in the middle of any row. `questions` tells those that rows
    /// wait for: one it does not know would pass for a wait, and a half-written row for nothing to remember. `allowance`
    /// is what a member may hold, and `work` holds the members' folders.
    pub fn due(
        &self,
        store: &ReadStore,
        questions: &dyn TellsQuestions,
        allowance: u8,
        work: &Path,
    ) -> Result<BTreeMap<String, Due>, CompanyError> {
        let awaiting = self.over(store)?;
        if awaiting.is_empty() {
            return Ok(BTreeMap::new());
        }
        let roster = self.roster;
        let plan = |id: &str| store.text(id, TaskFile::Plan);
        let open = Open::of(store)?;
        let told = questions.named_in(store, open.tasks())?;
        let wrote = |session: &str, ended: At| {
            let last = open.tasks().iter().filter_map(|task| {
                let since = task.events.iter().rev().take_while(|event| event.at > ended);
                since
                    .map(|event| (event.at, &event.session))
                    .find(|(_, by)| *by == session)
            });
            last.map(|(at, _)| at).max().unwrap_or(ended)
        };
        let awaiting: Vec<_> = awaiting
            .into_iter()
            .map(|(session, over)| (wrote(&session, over.at()), session, over))
            .collect();
        let board = Board::of(Crew::of(roster, allowance).past_hold(), open, plan, store.now(), &told)?;
        let due = awaiting.into_iter().filter_map(|(wrote, session, over)| {
            let (member, running) = (roster.by_session(&session)?, roster.running.get(&session)?);
            let writes = board.to_start(member).iter().any(|row| {
                let take = board.take(row).filter(|take| take.name == member.name);
                take.is_some_and(|take| take.at > running.since || matches!(over, Over::Reviews(_)))
            });
            let note = HandOver::of(work, &member.name);
            let due = Due {
                over,
                wrote,
                note,
                read: Vec::new(),
                left_open: LeftOpen::default(),
            };
            (!writes).then_some((session, due))
        });
        Ok(due.collect())
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The members of `roster` that begin an empty conversation before anything new, as [`FreshStart::awaiting`] finds
    /// them with whom the company names for it.
    pub fn awaiting_fresh(&self, roster: &Roster) -> Result<BTreeMap<String, EndedRow>, CompanyError> {
        Ok(self.fresh_start(roster, None).awaiting(self.store.as_ref())?)
    }

    /// The members whose memory nothing needs any more, as [`FreshStart::due`] finds them;
    /// `work` holds the members' folders.
    pub fn due_fresh(&self, roster: &Roster, work: &Path) -> Result<BTreeMap<String, Due>, CompanyError> {
        let allowance = self.config.routing.allowance;
        let reviews = FreshReviews::of(self.build)?;
        self.fresh_start(roster, reviews.as_ref())
            .due(self.store.as_ref(), &*self.questions, allowance, work)
    }

    fn fresh_start<'a>(&'a self, roster: &'a Roster, reviews: Option<&'a FreshReviews>) -> FreshStart<'a> {
        FreshStart {
            served: &self.config.routing.fresh_start,
            roster,
            reviews,
        }
    }
}
