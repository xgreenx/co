//! The owner's word from the page: each form makes one sentence, and the sentence is the word. The daemon writes it down
//! once, under a number, with the browser it came from; that number, looked up in the daemon's own log, is its proof.

use std::{
    fmt,
    num::NonZeroUsize,
};

use co_core::{
    At,
    Hex as _,
    Lenient,
    MANAGER,
    MemberName,
    Orbit,
    Refuses,
    TaskId,
    Way,
    WordId,
    daemon::Route,
};
use co_ledger::decisions::RowName;
use co_store::{
    called::called,
    order::Base,
};
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
};
use thiserror::Error;

use crate::{
    button::Mark,
    door::{
        Pass,
        Through,
    },
    files::{
        Attached,
        LaidName,
        Picked,
        Stored,
    },
};

mod change;
mod log;
mod mail;
mod reader;
mod said;
mod tell;

use change::Thing;

pub use change::{
    Applied,
    Changes,
    NotChanged,
};
pub use log::LogError;
pub(crate) use mail::NO_YES;
pub use mail::WordMail;
pub use reader::{
    CommentReader,
    NoPiece,
};
pub use said::{
    Answered,
    Came,
    Company,
    FileRooms,
    LONGEST,
    NotSaid,
    Speakers,
    TakesFiles,
    Words,
};
pub use tell::WorkNotices;

/// What the owner says with a form of the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "says", rename_all = "snake_case", deny_unknown_fields)]
pub enum Word {
    /// Answers an item of the owner's list.
    Answer {
        /// The item's number.
        item: u32,
        /// The mark of the item as the owner read it.
        mark: Mark,
        /// The answer.
        text: String,
    },
    /// Asks back about an item of the owner's list, which stays there.
    AskBack {
        /// The item's number.
        item: u32,
        /// The mark of the item as the owner read it.
        mark: Mark,
        /// What the owner asks.
        text: String,
    },
    /// Asks for a new task.
    Task {
        /// What it is about.
        text: String,
    },
    /// Writes to a member.
    Line {
        /// The member.
        to: MemberName,
        /// The line.
        text: String,
    },
    /// Says something about a task, open or closed, or about one row of its plan.
    About {
        /// The task.
        task: TaskId,
        /// The row; none for the whole task.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<RowName>,
        /// What it is.
        text: String,
    },
    /// Asks for one worker of a kind more or less.
    Staff {
        /// The kind, as `developer`.
        role: MemberName,
        /// Whether one more is asked for, not one less.
        more: bool,
    },
    /// Puts a member on a task, or on one row of its plan.
    Assign {
        /// The member.
        member: MemberName,
        /// The task.
        task: TaskId,
        /// The row; none for the task as a whole.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<RowName>,
    },
    /// Says which requests of a task the owner reads first.
    Free {
        /// The task.
        task: TaskId,
        /// Whether the critical ones alone need the owner.
        on: bool,
    },
    /// Says how soon a task is wanted.
    Orbit {
        /// The task.
        task: TaskId,
        /// Its new orbit.
        to: Orbit,
    },
    /// Says how soon a row of a task's plan is wanted.
    RowOrbit {
        /// The task.
        task: TaskId,
        /// The row.
        row: RowName,
        /// Its new orbit.
        to: Orbit,
    },
    /// Drops a row of a task's plan.
    Cancel {
        /// The task.
        task: TaskId,
        /// The row.
        row: RowName,
    },
    /// Wants a task at a place among the open ones.
    PlaceTask {
        /// The task.
        task: TaskId,
        /// The place, the first one being 1.
        at: NonZeroUsize,
        /// The order that the owner read.
        base: Base,
    },
    /// Wants a row at a place among the open ones of its task.
    PlaceRow {
        /// The task.
        task: TaskId,
        /// The row.
        row: RowName,
        /// The place, the first one being 1.
        at: NonZeroUsize,
        /// The order of the task's rows that the owner read.
        base: Base,
    },
    /// Wants a row at a place of its own among the open ones of all tasks, whatever the place of its task.
    SetRow {
        /// The task.
        task: TaskId,
        /// The row.
        row: RowName,
        /// The place, the first one being 1.
        at: NonZeroUsize,
        /// The list of such rows that the owner read.
        base: Base,
    },
    /// Wants a row back where the orders put it.
    UnsetRow {
        /// The task.
        task: TaskId,
        /// The row.
        row: RowName,
        /// The list of such rows that the owner read.
        base: Base,
    },
    /// Stops all work.
    Stop,
    /// Lets all work go on after a stop.
    GoOn,
    /// Puts an item of the owner's list off.
    Later {
        /// The item's number.
        item: u32,
        /// When it comes back, at the offset of the owner's clock.
        until: At,
    },
    /// Pauses a task, or lets it go on.
    Pause {
        /// The task.
        task: TaskId,
        /// Whether it pauses.
        on: bool,
    },
    /// Makes this Mac build slowly, or at full speed again.
    Quiet {
        /// Whether it builds slowly.
        on: bool,
    },
    /// Takes one of the owner's own words back.
    Undo {
        /// The word.
        word: WordId,
    },
    /// Hands a comment that nobody has read at its piece of work to the task's team lead.
    ToLead {
        /// The comment.
        word: WordId,
    },
}

/// What a word has beside its kind.
#[derive(Clone, Copy, Default)]
struct Parts<'w> {
    /// The text of a form that has one.
    text: Option<&'w str>,
    /// The task it names.
    task: Option<&'w TaskId>,
    /// The row of that task's plan it names.
    row: Option<&'w RowName>,
    /// The record that it changes alone, which held something else before; none for a word that nobody can take back.
    alters: Option<Altered<'w>>,
}

/// A record that a word changes.
#[derive(Clone, Copy)]
enum Altered<'w> {
    /// This of the task it names.
    Task(Thing<'w>),
    /// When an item of the owner's list comes back.
    Item,
    /// How this machine builds.
    Builds,
}

impl Word {
    /// The word a stored field holds; none for a form this `co` does not know, which a later one wrote: its line keeps
    /// its number and its sentence. It is for `deserialize_with`.
    fn known<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Word>, D::Error> {
        Lenient::deserialize(deserializer).map(Lenient::into_option)
    }

    /// What the owner typed; none where the form alone makes the sentence, or files came without a text. Only this is
    /// ever quoted as the owner's own text.
    pub fn typed(&self) -> Option<&str> {
        self.text().filter(|text| !text.is_empty())
    }

    /// What each kind of word has and changes: the one list of the kinds that the look-ups below and beside read.
    fn parts(&self) -> Parts<'_> {
        let none = Parts::default();
        let text = |text| Parts {
            text: Some(text),
            ..none
        };
        let task = |task| Parts {
            task: Some(task),
            ..none
        };
        let at_row = |id, row| Parts {
            row: Some(row),
            ..task(id)
        };
        let alters = |altered| Parts {
            alters: Some(altered),
            ..none
        };
        let sets = |thing, id| Parts {
            alters: Some(Altered::Task(thing)),
            ..task(id)
        };
        match self {
            Word::Answer { text: typed, .. }
            | Word::AskBack { text: typed, .. }
            | Word::Task { text: typed }
            | Word::Line { text: typed, .. } => text(typed),
            Word::About {
                task: id,
                row,
                text: typed,
            } => Parts {
                task: Some(id),
                row: row.as_ref(),
                ..text(typed)
            },
            Word::Assign { task: id, row, .. } => Parts {
                row: row.as_ref(),
                ..task(id)
            },
            Word::PlaceTask { task: id, .. } => task(id),
            Word::PlaceRow { task: id, row, .. }
            | Word::SetRow { task: id, row, .. }
            | Word::UnsetRow { task: id, row, .. } => at_row(id, row),
            Word::Free { task, .. } => sets(Thing::Free, task),
            Word::Orbit { task, .. } => sets(Thing::Orbit, task),
            Word::RowOrbit { task, row, .. } => Parts {
                row: Some(row),
                ..sets(Thing::Row(row), task)
            },
            Word::Cancel { task, row } => Parts {
                row: Some(row),
                ..sets(Thing::Cancel(row), task)
            },
            Word::Pause { task, .. } => sets(Thing::Pause, task),
            Word::Later { .. } => alters(Altered::Item),
            Word::Quiet { .. } => alters(Altered::Builds),
            Word::Staff { .. }
            | Word::Stop
            | Word::GoOn
            | Word::Undo { .. }
            | Word::ToLead { .. } => none,
        }
    }

    /// The text of a form that has one, empty where files came alone.
    fn text(&self) -> Option<&str> {
        self.parts().text
    }

    /// The task it names; none for a form without one, which may still belong to the task of its item or of the word it
    /// takes back or hands on.
    pub fn task(&self) -> Option<&TaskId> {
        self.parts().task
    }

    /// The word that it takes back or hands on, in whose task it stands.
    pub fn names(&self) -> Option<WordId> {
        match self {
            Word::Undo { word } | Word::ToLead { word } => Some(*word),
            _ => None,
        }
    }

    /// The row it names, by what it says there or changes of it.
    pub fn row(&self) -> Option<&RowName> {
        self.parts().row
    }

    /// The row it says something about.
    pub fn at_row(&self) -> Option<&RowName> {
        match self {
            Word::About { row, .. } => row.as_ref(),
            _ => None,
        }
    }

    /// Whether the owner can take it back: it changed a record alone, which held something else before.
    pub fn undoable(&self) -> bool {
        self.parts().alters.is_some()
    }

    /// Whether the program does what it says, so that nobody has to answer it.
    pub fn by_program(&self) -> bool {
        self.undoable()
            || matches!(
                self,
                Word::Stop
                    | Word::GoOn
                    | Word::Undo { .. }
                    | Word::ToLead { .. }
                    | Word::Assign { row: Some(_), .. }
                    | Word::PlaceTask { .. }
                    | Word::PlaceRow { .. }
                    | Word::SetRow { .. }
                    | Word::UnsetRow { .. }
            )
    }

    /// The sentence it makes. `about` is what it answers or takes back, in words: the item's question, or the sentence of
    /// the word that [`Word::Undo`] or [`Word::ToLead`] names. `files`: how many it carries.
    fn sentence(&self, about: &str, files: usize) -> String {
        let written = |text| Written { text, files };
        match self {
            Word::Answer { text, .. } => format!("“{about}”: {}", written(text)),
            Word::AskBack { text, .. } => {
                format!("“{about}”, asks back: {}", written(text))
            }
            Word::Task { text } => format!("A new task: {}", written(text)),
            Word::Line { to, text } => {
                format!("To {}: {}", called(to.as_str()), written(text))
            }
            Word::About {
                task,
                row: None,
                text,
            } => format!("About {task}: {}", written(text)),
            Word::About {
                task,
                row: Some(row),
                text,
            } => format!("About {task}/{row}: {}", written(text)),
            Word::Staff { role, more: true } => {
                format!("One more {:#}.", called(role.as_str()))
            }
            Word::Staff { role, more: false } => {
                format!("Remove one {:#}.", called(role.as_str()))
            }
            Word::Assign { member, task, row } => {
                let member = called(member.as_str());
                match row {
                    Some(row) => format!("Move {member} to row {row} of {task}."),
                    None => format!("Move {member} to {task}."),
                }
            }
            Word::Free { task, on: true } => {
                format!("In {task}, ask me only about critical pull requests.")
            }
            Word::Free { task, on: false } => {
                format!("In {task}, ask me before every merge.")
            }
            Word::Orbit { task, to } => format!("Move {task} to {}.", Place(*to)),
            Word::RowOrbit { task, row, to } => {
                format!("Move {row} of {task} to {}.", Place(*to))
            }
            Word::Cancel { task, row } => format!("Cancel {row} of {task}."),
            Word::PlaceTask { task, at, .. } => {
                format!("Put {task} at place {at} of all tasks.")
            }
            Word::PlaceRow { task, row, at, .. } => {
                format!("Put {row} at place {at} in {task}.")
            }
            Word::SetRow { task, row, at, .. } => {
                format!("Set {row} of {task} to place {at} of all subtasks.")
            }
            Word::UnsetRow { task, row, .. } => {
                format!("Take the place of its own back from {row} of {task}.")
            }
            Word::Stop => "Stop all work.".to_owned(),
            Word::GoOn => "Let all work go on.".to_owned(),
            Word::Later { item, until } => {
                format!(
                    "Item {item} comes back on {}.",
                    until.civil().strftime("%-d %B %Y at %H:%M")
                )
            }
            Word::Pause { task, on: true } => {
                format!("Nobody starts anything new in {task}.")
            }
            Word::Pause { task, on: false } => format!("Continue {task}."),
            Word::Quiet { on: true } => {
                "This Mac builds one thing at a time, slowly.".to_owned()
            }
            Word::Quiet { on: false } => "This Mac builds at full speed.".to_owned(),
            Word::Undo { .. } => format!("Undo: {about}"),
            Word::ToLead { .. } => format!("Ask the lead now: {about}"),
        }
    }
}

/// The text of a sentence, or how many files stand for it.
struct Written<'a> {
    text: &'a str,
    files: usize,
}

impl fmt::Display for Written<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.text, self.files) {
            ("", 1) => f.write_str("a file"),
            ("", files) => write!(f, "{files} files"),
            (text, _) => f.write_str(text),
        }
    }
}

/// An orbit by its name on the page.
struct Place(Orbit);

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Orbit::Now => "Now",
            Orbit::Next => "Next",
            Orbit::Later => "Later",
        })
    }
}

/// The number a page draws for each form it shows: the same form sent twice carries the same one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FormId(String);

/// A text that is no form's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a form's number: 32 digits of 0 to 9 and a to f")]
pub struct NotAFormId;

impl FormId {
    /// How many hex digits it has: 128 random bits, so no page draws another's.
    const DIGITS: usize = 32;
}

co_core::checked_text!(
    FormId,
    |text| text.len() == FormId::DIGITS && text.is_hex(),
    NotAFormId,
    |_| NotAFormId
);

/// A word as the log keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    /// Its number.
    pub id: WordId,
    /// The form it came with.
    pub form: FormId,
    /// When the daemon wrote it down.
    pub at: At,
    /// The browser it came from, by the name the owner let it in under.
    pub browser: String,
    /// The way it came in.
    #[serde(default, deserialize_with = "Way::known")]
    pub way: Way,
    /// The sentence the owner sent.
    pub sentence: String,
    /// The form's fields; none for a form that a later `co` wrote.
    #[serde(default, deserialize_with = "Word::known")]
    pub word: Option<Word>,
    /// The files the owner sent with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attached>,
}

impl Said {
    /// What the owner typed; none for a sentence the program wrote.
    pub fn typed(&self) -> Option<&str> {
        self.word.as_ref().and_then(Word::typed)
    }

    /// The member it is a line to; none for the manager's, who reads every word.
    pub fn reader(&self) -> Option<&MemberName> {
        match &self.word {
            Some(Word::Line { to, .. }) if to.as_str() != MANAGER => Some(to),
            _ => None,
        }
    }

    /// What the owner typed, to be put on record as the owner's own words.
    pub fn quote(&self) -> Result<&str, NoQuote> {
        match &self.word {
            Some(word) => word.typed().ok_or(NoQuote::Pressed(self.id)),
            None => Err(NoQuote::Unknown(self.id)),
        }
    }

    /// What the owner typed, where it can end a hold or a stop: a line to a member never does, nor a sentence about a
    /// task.
    pub fn lifts(&self) -> Result<&str, NoQuote> {
        if let Some(to) = self.reader() {
            return Err(NoQuote::ToMember {
                id: self.id,
                to: to.clone(),
            });
        }
        match &self.word {
            Some(Word::About { task, .. }) => Err(NoQuote::About {
                id: self.id,
                task: task.clone(),
            }),
            _ => self.quote(),
        }
    }
}

/// Why a word gives no words of the owner's.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NoQuote {
    /// The form alone made its sentence.
    #[error("{0} was pressed, not typed: its sentence is the program's")]
    Pressed(WordId),
    /// A later `co` wrote it.
    #[error("{0} has a form this co does not know")]
    Unknown(WordId),
    /// It was written to one member.
    #[error("{id} is a line to {}: only one to the {} lifts", called(.to.as_str()), called(MANAGER))]
    ToMember {
        /// The word.
        id: WordId,
        /// The member.
        to: MemberName,
    },
    /// It is about one task.
    #[error("{id} is about {task}: only a line to the {} lifts", called(MANAGER))]
    About {
        /// The word.
        id: WordId,
        /// The task.
        task: TaskId,
    },
}

impl Refuses for NoQuote {}

/// What the owner reads before a word goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    /// The sentence the form makes.
    pub sentence: String,
    /// The mark of the form, its files and its sentence.
    pub mark: Mark,
}

impl Asked {
    /// `sentence`, which `word` makes with `files`.
    fn of(
        word: &Word,
        files: &[Picked],
        sentence: String,
    ) -> Result<Asked, serde_json::Error> {
        let mark = Mark::of(&(word, files, &sentence))?;
        Ok(Asked { sentence, mark })
    }
}

/// A word as the page sends it, once the owner read its sentence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    /// The number the page drew for the form.
    pub form: FormId,
    /// The word.
    pub word: Word,
    /// The files it carries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Picked>,
    /// The mark of the sentence that was read.
    pub mark: Mark,
}

/// What a word from the page became.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Worded {
    /// Its sentence, for the owner to read.
    Ask(Asked),
    /// It is written down.
    Said {
        /// Its number.
        id: WordId,
        /// Its sentence.
        sentence: String,
        /// Whether the owner can take it back.
        undoable: bool,
    },
    /// It did not do what it says, for this reason. The reason repeats nothing the owner typed.
    Refused(String),
}

/// `word.file_room`: whether the browser with this pass may send a file now. It deletes the files that waited too long.
pub struct FileRoomRoute;

/// Whether a browser may send a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileRoom {
    /// It may.
    Free,
    /// Too many files wait for a word, or the disk is full.
    Full,
    /// No browser holds the pass.
    Stranger,
}

impl Route for FileRoomRoute {
    const NAME: &'static str = "word.file_room";
    type Ask = Through<Pass>;
    type Answer = FileRoom;
}

/// `word.speaker`: whether the browser with this pass may speak into the page's microphone, which only a signed-in
/// browser may.
pub struct SpeakerRoute;

impl Route for SpeakerRoute {
    const NAME: &'static str = "word.speaker";
    type Ask = Through<Pass>;
    type Answer = bool;
}

/// `word.take_file`: takes a file that a member's command laid, for an answer or a note, where there is the room that the
/// owner's own files need; none where there is not. It deletes the files that waited too long.
pub struct TakeFileRoute;

impl Route for TakeFileRoute {
    const NAME: &'static str = "word.take_file";
    type Ask = LaidName;
    type Answer = Option<Stored>;
}

/// `word.show`: the owner's word of a number, for any member. No route writes one.
pub struct ShowRoute;

impl Route for ShowRoute {
    const NAME: &'static str = "word.show";
    type Ask = WordId;
    type Answer = Said;
    const WRITES: bool = false;
}
