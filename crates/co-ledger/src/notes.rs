//! Notes: what a member learned, with the moment another member needs it.
//!
//! One log outside every task, `notes/events.jsonl` on the tasks branch. A new note waits for a reader; a live one is
//! found by a question, and shown at its event where it has one; an ended one stays in the log and is over for good. A
//! note that replaces another ends it by going live.

mod form;
mod near;
mod place;
mod quotation;
mod showing;

pub use form::{
    AnyOf,
    Checked,
    Event,
    Form,
    How,
    Known,
    KnownError,
    Needed,
    NoForm,
    On,
    Program,
    Shown,
    Text,
    TextError,
    Topic,
    Touch,
    Without,
    refuse_secret,
};
pub use near::{
    Near,
    Topics,
};
pub use place::{
    Place,
    Source,
};
pub use quotation::Quotation;
pub use showing::{
    Showing,
    Showings,
};

use co_core::{
    Approvals,
    At,
    DecisionId,
    NoteId,
    Refusal,
    blank,
};
use co_store::{
    log::LogRow,
    store::StoreError,
    task::Tasks,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::BTreeMap,
    fmt,
    str::FromStr,
};

use self::form::NoteMoment;
use crate::{
    log::{
        LogError,
        Rows,
        Version,
    },
    signature::Signature,
};

/// Who writes the note of a decision that somebody can use again.
pub const JUDGE: &str = "judge";

/// A note as its row in the log holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// Its id.
    pub id: NoteId,
    /// When it was written.
    pub at: At,
    /// The member who wrote it.
    pub by: String,
    /// The task its writer worked on.
    #[serde(default, with = "blank")]
    pub task: Option<String>,
    /// What its writer gave.
    #[serde(flatten)]
    pub form: Form,
}

/// A note with what the later rows of the log made of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// The note, with its text as its reader put it right.
    pub note: Note,
    /// Where it stands.
    pub state: State,
    /// The topic its reader gave it in place of what its writer named, for good: a better event is a note of its own.
    instead: Option<Needed>,
    /// The topic its reader gave it beside what its writer named, for a question to find it by.
    found: Option<Topic>,
    /// What a member said later of its moment.
    moment: Option<NoteMoment>,
    /// Its last move; none for a note nobody judged yet, or one another note replaced.
    pub moved: Option<Moved>,
}

/// Who moved a note, when and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// When.
    pub at: At,
    /// The member.
    pub by: String,
    /// Why, in the member's words.
    pub because: String,
}

/// Where a note stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It waits for a reader and is shown to no one.
    Waiting,
    /// Its reader let it in: a question finds it, and its event brings it.
    Live,
    /// It is over.
    Ended(End),
}

/// How a note ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// A member ended it.
    Moved(Ending),
    /// This note replaced it.
    Replaced(NoteId),
}

/// Why a member ends a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ending {
    /// The reader does not let it in.
    Refused,
    /// Its source is gone, or a decision says otherwise.
    Overturned,
    /// Its program is live.
    Built,
    /// It is not true.
    Wrong,
    /// It was shown and does not help.
    Unhelpful,
}

/// A move, and the reason it is made.
#[derive(Clone, Debug)]
pub struct Moving<'a> {
    /// Where the note goes.
    pub to: Move,
    /// Why.
    pub because: &'a str,
}

/// Where a member moves a note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Move {
    /// To the reader again.
    Waiting,
    /// To those who need it.
    Live {
        /// The topic that takes the place of an event its reader turned down.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        topic: Option<Topic>,
        /// What a question finds it by beside its event, which stands.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        found: Option<Topic>,
        /// Its text put right; none when it stands as its writer gave it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<Text>,
    },
    /// Out.
    Ended {
        /// Why.
        why: Ending,
    },
}

/// Every note ever written, by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    /// Each note, by its id.
    held: BTreeMap<NoteId, Standing>,
    /// Whether a line was left out, so that what the notes hold is less than the log.
    partial: bool,
}

/// A line of the notes log, which only a change of the [`Notes`] makes.
#[derive(Debug, Serialize, Deserialize)]
pub struct Line {
    v: Version,
    #[serde(flatten)]
    row: Row,
}

impl LogRow for Line {
    const FOLDER: &'static str = "notes";
}

impl Rows for Line {
    const LOG: &'static str = Self::FOLDER;
}

/// What a line of the notes log records.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Row {
    /// A note written.
    Added(Box<Note>),
    /// A note moved.
    Moved {
        id: NoteId,
        at: At,
        by: String,
        to: Move,
        because: String,
    },
    /// What a member said later of a note's moment.
    Moment {
        id: NoteId,
        at: At,
        by: String,
        moment: NoteMoment,
    },
}

co_core::named!(Ending);

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            State::Waiting => f.write_str("waiting"),
            State::Live => f.write_str("live"),
            State::Ended(End::Moved(why)) => write!(f, "over: {why}"),
            State::Ended(End::Replaced(new)) => write!(f, "over: {new} replaced it"),
        }
    }
}

impl From<&Move> for State {
    fn from(to: &Move) -> State {
        match to {
            Move::Waiting => State::Waiting,
            Move::Live { .. } => State::Live,
            Move::Ended { why } => State::Ended(End::Moved(*why)),
        }
    }
}

impl Standing {
    /// What the note is needed for now: its reader's topic, else what its writer named.
    pub fn needed(&self) -> &Needed {
        self.instead.as_ref().unwrap_or(&self.note.form.needed)
    }

    /// The event that brings it by itself: the one a member gave it later, else the one it is needed for.
    pub fn event(&self) -> Option<&Event> {
        match (&self.moment, self.needed()) {
            (Some(NoteMoment::Event(event)), _) | (_, Needed::Event(event)) => {
                Some(event)
            }
            (_, Needed::Topic(_)) => None,
        }
    }

    /// Each topic it is found by in words: the one its reader gave it, then what its writer named, then what took its place.
    pub fn topics(&self) -> impl Iterator<Item = &Topic> {
        let named = [Some(&self.note.form.needed), self.instead.as_ref()];
        let named = named.into_iter().flatten().filter_map(Needed::topic);
        let mut all: Vec<&Topic> = self.found.iter().collect();
        for topic in named {
            if !all.contains(&topic) {
                all.push(topic);
            }
        }
        all.into_iter()
    }

    /// The first of its [`Standing::topics`].
    pub fn topic(&self) -> Option<&Topic> {
        self.topics().next()
    }
}

impl State {
    /// Whether a member may move a note that stands here `to`. The reader alone refuses, so only a waiting one.
    fn allows(self, to: &Move) -> bool {
        match (self, to) {
            (State::Waiting, Move::Live { .. }) | (State::Live, Move::Waiting) => true,
            (State::Live, Move::Ended { why }) => *why != Ending::Refused,
            (State::Waiting, Move::Ended { .. }) => true,
            _ => false,
        }
    }
}

impl FromStr for Notes {
    type Err = LogError;

    /// The notes the log's text records.
    fn from_str(log: &str) -> Result<Self, Self::Err> {
        let mut notes = Notes::default();
        for Line { row, .. } in Line::rows(log)? {
            notes.take(row)?;
        }
        Ok(notes)
    }
}

impl Notes {
    /// The notes the store's log records.
    pub fn of(tasks: &(impl Tasks + ?Sized)) -> Result<Notes, LogError> {
        Line::log_text(tasks)?.parse()
    }

    /// The notes `log` records, and why each line it left out does not read: a line damaged or of a later co costs its
    /// own row alone. For readers: such notes take no new row, whose id or place could be another's.
    pub fn readable(log: &str) -> (Notes, Vec<LogError>) {
        let mut notes = Notes::default();
        let mut unread = Vec::new();
        for line in Line::each(log) {
            if let Err(error) = line.and_then(|Line { row, .. }| notes.take(row)) {
                unread.push(error);
            }
        }
        notes.partial = !unread.is_empty();
        (notes, unread)
    }

    /// The [`Notes::readable`] of the store's log, each line that does not read named in co's own log: for who must go on all the
    /// same.
    pub fn legible(tasks: &(impl Tasks + ?Sized)) -> Result<Notes, StoreError> {
        let (notes, unread) = Notes::readable(&Line::log_text(tasks)?);
        for error in unread {
            tracing::warn!(%error, "a line of the notes log does not read");
        }
        Ok(notes)
    }

    /// The note `id`, or a refusal when the log has none.
    pub fn note(&self, id: NoteId) -> Result<&Standing, Refusal> {
        let standing = self.held.get(&id);
        standing.ok_or_else(|| Refusal::new(format!("there is no note {id}")))
    }

    /// The notes their reader let in, in the order they were written.
    pub fn live(&self) -> impl Iterator<Item = &Standing> {
        self.held
            .values()
            .filter(|standing| standing.state == State::Live)
    }

    /// The live notes that an event brings, which a member is shown without a question.
    pub fn shown(&self) -> impl Iterator<Item = &Standing> {
        self.live().filter(|standing| standing.event().is_some())
    }

    /// The live notes that no event brings and whose writer did not say when they matter.
    pub fn unplaced(&self) -> impl Iterator<Item = &Standing> {
        self.live().filter(|standing| {
            standing.event().is_none() && !standing.topics().any(Topic::is_when)
        })
    }

    /// The notes that wait for a reader, in the order they were written.
    pub fn waiting(&self) -> impl Iterator<Item = &Standing> {
        self.held
            .values()
            .filter(|standing| standing.state == State::Waiting)
    }

    /// The notes not over whose source stands where `source` does, whatever words each quotes.
    pub fn resting_on(&self, source: &Source) -> impl Iterator<Item = &Standing> {
        self.held.values().filter(move |standing| {
            !matches!(standing.state, State::Ended(_))
                && standing.note.form.source.same_place(source)
        })
    }

    /// The lines that end each note the judge made of the decision `id`, which says something else by now or nothing any more.
    /// None from a log that does not read whole: what the owner decided is not refused for it.
    pub fn end_judged(
        &self,
        id: DecisionId,
        because: &str,
        signature: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<Vec<Line>, Refusal> {
        if self.partial {
            tracing::warn!(%id, "the notes on a decision stay as they are: a line of their log does not read");
            return Ok(Vec::new());
        }
        let source = Source::Decision { id };
        let judged = self.resting_on(&source);
        let judged = judged.filter(|standing| standing.note.by == JUDGE);
        let end = |standing: &Standing| {
            let to = Move::Ended {
                why: Ending::Overturned,
            };
            let moving = Moving { to, because };
            let moved = self.move_to(standing.note.id, moving, signature, approvals);
            moved.map(|(_, line)| line)
        };
        judged.map(end).collect()
    }

    /// What the decision `new` does to the notes on `old`, which it replaces: the judge's end, for the new one is judged for
    /// itself, and each live one of a member's goes back to its reader. The lines, and the notes that go back.
    pub fn decision_replaced(
        &self,
        (old, new): (DecisionId, DecisionId),
        signature: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<(Vec<Line>, Vec<NoteId>), Refusal> {
        let because = format!("{new} replaces {old}");
        let mut lines = self.end_judged(old, &because, signature, approvals)?;
        let mut back = Vec::new();
        if self.partial {
            return Ok((lines, back));
        }
        for standing in self.resting_on(&Source::Decision { id: old }) {
            if standing.state == State::Live && standing.note.by != JUDGE {
                let moving = Moving {
                    to: Move::Waiting,
                    because: &because,
                };
                lines.push(
                    self.move_to(standing.note.id, moving, signature, approvals)?
                        .1,
                );
                back.push(standing.note.id);
            }
        }
        Ok((lines, back))
    }

    /// The note of `by` that says `form` already and is not over, wherever `form` was learned.
    pub fn same(&self, form: &Checked, by: &str) -> Option<&Standing> {
        let said = Form {
            learned_in: None,
            ..Form::from(form.clone())
        };
        self.live().chain(self.waiting()).find(|standing| {
            let old = &standing.note;
            let learned_in = old.form.learned_in.clone();
            let said = Form {
                learned_in,
                ..said.clone()
            };
            old.by == by && old.form == said
        })
    }

    /// The note `by` writes at `now` while it works on `task`, which waits for a reader, and the line that records it.
    /// Refused when it extends a note that is over, or replaces one that is not live.
    pub fn add(
        &self,
        form: Checked,
        by: &str,
        task: Option<String>,
        now: At,
    ) -> Result<(Standing, Line), Refusal> {
        let form = Form::from(form);
        for touch in &form.touches {
            let Known::Note(old) = touch.what else {
                continue
            };
            let state = self.note(old)?.state;
            let stands = match touch.how {
                How::Extends => !matches!(state, State::Ended(_)),
                How::Replaces => state == State::Live,
            };
            if !stands {
                return Err(Refusal::new(format!(
                    "{old} is {state}: no note {} it",
                    touch.how
                )));
            }
        }
        let last = self.held.last_key_value().map(|(id, _)| *id);
        let note = Note {
            id: last.map_or(NoteId::after(0), NoteId::next),
            at: now,
            by: by.to_owned(),
            task,
            form,
        };
        self.with(note.id, Row::Added(Box::new(note)))
    }

    /// The note `id` moved as `moving` says, signed `signature`, and the line that records it.
    /// Refused when the reason or a reader's topic is empty or holds a credential `approvals` names, or when its text put
    /// right is none a note may have.
    pub fn move_to(
        &self,
        id: NoteId,
        moving: Moving<'_>,
        signature: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<(Standing, Line), Refusal> {
        let Moving { to, because } = moving;
        let Standing { state, note, .. } = self.note(id)?;
        if !state.allows(&to) {
            return Err(Refusal::new(format!(
                "{id} is {state}, so it does not become {}",
                State::from(&to)
            )));
        }
        if let Move::Live { topic, found, text } = &to {
            topic
                .iter()
                .chain(found)
                .try_for_each(|topic| topic.check(approvals))?;
            if let Some(text) = text {
                let text = text.clone();
                Form {
                    text,
                    ..note.form.clone()
                }
                .checked(approvals)?;
            }
        }
        let because = because.trim();
        if because.is_empty() {
            return Err(Refusal::new(format!("{id} moves with a reason")));
        }
        refuse_secret([because], approvals)?;
        let row = Row::Moved {
            id,
            at: signature.at,
            by: signature.by.to_owned(),
            to,
            because: because.to_owned(),
        };
        self.with(id, row)
    }

    /// The note `id` with the `event` that brings it, signed `signature`, and the line that records it. Refused for a note
    /// that is over, and for an event that holds an empty text or a credential `approvals` names.
    pub fn give_moment(
        &self,
        id: NoteId,
        event: Event,
        signature: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<(Standing, Line), Refusal> {
        let standing = self.note(id)?;
        if let State::Ended(_) = standing.state {
            return Err(Refusal::new(format!(
                "{id} is {}, so nothing brings it",
                standing.state
            )));
        }
        event.check(approvals)?;
        let row = Row::Moment {
            id,
            at: signature.at,
            by: signature.by.to_owned(),
            moment: NoteMoment::Event(event),
        };
        self.with(id, row)
    }

    /// The note `id` once `row` is read, and the line that records the row.
    fn with(&self, id: NoteId, row: Row) -> Result<(Standing, Line), Refusal> {
        if self.partial {
            return Err(Refusal::new(
                "the notes log holds a line that does not read: mend it first",
            ));
        }
        let mut notes = self.clone();
        notes.take(row.clone())?;
        Ok((notes.note(id)?.clone(), Line { v: Version, row }))
    }

    /// Reads one more row. One about a note the log lacks changes nothing; one that adds a note it holds is refused.
    fn take(&mut self, row: Row) -> Result<(), LogError> {
        match row {
            Row::Added(note) => {
                if self.held.contains_key(&note.id) {
                    return Err(LogError::Repeated {
                        folder: Line::FOLDER,
                        id: note.id.to_string(),
                    });
                }
                let standing = Standing {
                    note: *note,
                    state: State::Waiting,
                    instead: None,
                    found: None,
                    moment: None,
                    moved: None,
                };
                self.held.insert(standing.note.id, standing);
            }
            Row::Moved {
                id,
                at,
                by,
                to,
                because,
            } => {
                let Some(standing) = self.held.get_mut(&id) else {
                    return Ok(());
                };
                standing.state = State::from(&to);
                if let Move::Live { topic, found, text } = to {
                    standing.found = found.or_else(|| standing.found.take());
                    if let Some(topic) = topic {
                        standing.instead = Some(Needed::Topic(topic));
                        // Its reader turned down the event that stood.
                        standing.moment = None;
                    }
                    if let Some(text) = text {
                        standing.note.form.text = text;
                    }
                }
                standing.moved = Some(Moved { at, by, because });
                if standing.state == State::Live {
                    self.replace_by(id);
                }
            }
            Row::Moment { id, moment, .. } => {
                if let Some(standing) = self.held.get_mut(&id) {
                    standing.moment = Some(moment);
                }
            }
        }
        Ok(())
    }

    /// Ends each note the live note `new` replaces.
    fn replace_by(&mut self, new: NoteId) {
        let replaced: Vec<NoteId> = match self.held.get(&new) {
            Some(standing) => standing.note.form.replaced().collect(),
            None => return,
        };
        for old in replaced {
            if let Some(standing) = self.held.get_mut(&old)
                && !matches!(standing.state, State::Ended(_))
            {
                standing.state = State::Ended(End::Replaced(new));
                standing.moved = None;
            }
        }
    }
}
