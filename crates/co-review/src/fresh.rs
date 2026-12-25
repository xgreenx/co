//! Members whose memory still holds a row they ended: each begins an empty conversation before it takes the next one.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use co_core::daemon::Route;
use co_core::{At, Body, Event, ForWhom, MANAGER, TEAM_LEAD};
use co_messages::messages::record::MessageId;
use co_store::raised::TellsQuestions;
use co_store::roster::Roster;
use co_store::store::{ReadStore, StoreError};
use co_store::task::{TaskFile, Tasks as _};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::company::{Company, CompanyError, Named as _};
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
    /// The row it ended last.
    pub ended: EndedRow,
    /// When it last wrote to a task's log, that end included: an older note says nothing of it.
    pub wrote: At,
    /// Its note.
    pub note: HandOver,
    /// The messages it read since it wrote that: the note says nothing of them.
    pub read: Vec<MessageId>,
}

impl Due {
    /// Whether its note is newer than all it wrote to a task's log, so that it can begin anew.
    pub fn noted(&self) -> bool {
        self.note.written_since(self.wrote)
    }

    /// What tells the member to write its note.
    pub fn asks_note(&self) -> String {
        let (ended, note) = (&self.ended, self.note.0.display());
        format!(
            "You ended {ended}, so your next work begins in an empty conversation: `co` offers you nothing before, and \
             clears this one by itself once your note stands. Write {note} anew: the next conversation knows that file \
             and your card, nothing else. Into it go your standing duties, every limit you were given, by whom and until \
             when, such as a folder that stays closed, what you promised and to whom, your open rows with their next \
             step, and each open request with its link and what is left on it. Keep it under 9 KB, so that one read \
             shows it whole. The note is a plain file: of a finding told by message alone it names the message's id, \
             never the finding. Then end your turn."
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
        let (ended, note) = (&self.ended, self.note.0.display());
        format!(
            "This conversation is new: you ended {ended} in the last one, whose memory is gone. Read {note} first, \
             which you wrote for yourself there, with the Read tool, since `cat` cuts a long file, and go on from \
             it.{}",
            self.missed()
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

/// Whose sessions begin an empty conversation once a row of their own has ended.
#[derive(Clone, Copy)]
pub struct FreshStart<'a> {
    /// Whom the company names for it.
    pub served: &'a ForWhom,
    /// The staff.
    pub roster: &'a Roster,
}

impl FreshStart<'_> {
    /// The members that begin an empty conversation before anything new, by session, each with the row it ended last
    /// since its conversation began, as the logs of `store`'s tasks tell. Only those named for it; never a manager or
    /// a team lead, who end rows that others did; and only sessions whose conversation `co` knows: any other could not
    /// be told to begin one.
    pub fn awaiting(&self, store: &ReadStore) -> Result<BTreeMap<String, EndedRow>, StoreError> {
        let FreshStart { served, roster } = *self;
        let members = roster.members().iter().filter(|member| {
            let named = served.serves(&member.name);
            named && ![MANAGER, TEAM_LEAD].contains(&member.role.as_str())
        });
        let since: BTreeMap<&str, At> = members
            .filter_map(|member| Some((member.session.as_str(), roster.running.get(&member.session)?.since)))
            .collect();
        let mut awaiting: BTreeMap<String, EndedRow> = BTreeMap::new();
        let Some(oldest) = since.values().min() else {
            return Ok(awaiting);
        };
        let listing = store.tasks()?;
        for task in listing.iter() {
            for event in task.events.iter().rev().take_while(|event| event.at > *oldest) {
                if since.get(event.session.as_str()).is_none_or(|since| event.at <= *since) {
                    continue;
                }
                let Some(ended) = EndedRow::of(&task.id, event) else {
                    continue;
                };
                match awaiting.get_mut(&event.session) {
                    Some(last) if last.at >= ended.at => {}
                    Some(last) => *last = ended,
                    None => {
                        awaiting.insert(event.session.clone(), ended);
                    }
                }
            }
        }
        Ok(awaiting)
    }

    /// Those of [`FreshStart::awaiting`] whose memory nothing needs any more: none that still writes a row it took in
    /// the same conversation, which it can work on now, or could without a hold of the owner's, and has no open request
    /// for. `questions` tells those that rows
    /// wait for: one it does not know would pass for a wait, and a half-written row for nothing to remember. `allowance`
    /// is what a member may hold, and `work` holds the members' folders.
    pub fn due(
        &self,
        store: &ReadStore,
        questions: &dyn TellsQuestions,
        allowance: u8,
        work: &Path,
    ) -> Result<BTreeMap<String, Due>, CompanyError> {
        let awaiting = self.awaiting(store)?;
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
            .map(|(session, ended)| (wrote(&session, ended.at), session, ended))
            .collect();
        let board = Board::of(Crew::of(roster, allowance).past_hold(), open, plan, store.now(), &told)?;
        let due = awaiting.into_iter().filter_map(|(wrote, session, ended)| {
            let (member, running) = (roster.by_session(&session)?, roster.running.get(&session)?);
            let writes = board.to_start(member).iter().any(|row| {
                let take = board.take(row).filter(|take| take.name == member.name);
                take.is_some_and(|take| take.at > running.since)
            });
            let note = HandOver::of(work, &member.name);
            let due = Due {
                ended,
                wrote,
                note,
                read: Vec::new(),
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
        let served = &self.config.routing.fresh_start;
        Ok(FreshStart { served, roster }.awaiting(self.store.as_ref())?)
    }

    /// Those of [`Company::awaiting_fresh`] whose memory nothing needs any more, as [`FreshStart::due`] finds them;
    /// `work` holds the members' folders.
    pub fn due_fresh(&self, roster: &Roster, work: &Path) -> Result<BTreeMap<String, Due>, CompanyError> {
        let routing = &self.config.routing;
        let served = &routing.fresh_start;
        FreshStart { served, roster }.due(self.store.as_ref(), &*self.questions, routing.allowance, work)
    }
}
