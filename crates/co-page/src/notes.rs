//! `page.notes`: what the members learned, and how each note reaches who needs it.

use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    At,
    MemberName,
    NoteId,
    Refusal,
    daemon::{
        Route,
        Serves,
    },
};
use co_ledger::notes::{
    AnyOf,
    Line as NoteLine,
    Notes,
    On,
    Showing,
    Showings,
    Standing,
    Topic,
};
use co_messages::members::KeptStaff;
use co_shown::{
    Line,
    Screens,
};
use co_store::{
    log::LogRow as _,
    store::ReadStore,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::reader::Reader;

/// `page.notes`: the live notes in the order they were written.
pub struct NotesRoute;

impl Route for NotesRoute {
    const NAME: &'static str = "page.notes";
    type Ask = ();
    type Answer = Learned;
    const WRITES: bool = false;
}

/// What the members learned.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learned {
    /// The live notes.
    pub notes: Vec<LiveNote>,
    /// How many wait for a reader, and are shown to no one.
    pub waiting: usize,
    /// How many lines of the notes and of their showings do not read, so that something is missing here.
    pub unread: usize,
}

/// A live note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveNote {
    /// Its id.
    pub id: NoteId,
    /// What it says.
    pub text: Line,
    /// Who wrote it; none for a writer whose name is no member's.
    pub by: Option<MemberName>,
    /// Since when it stands as it does.
    pub since: At,
    /// The repositories it is for; every one when empty.
    pub repositories: Vec<Line>,
    /// The roles it is for; every role when empty.
    pub roles: Vec<Line>,
    /// What brings it up; none for one that nobody is shown until it has such an event.
    pub event: Option<Trigger>,
    /// The question that finds it.
    pub question: Option<Question>,
    /// What a program would do in its place.
    pub program: Option<Line>,
    /// Where its writer worked when it learned it, a repository or a folder.
    pub learned_in: Option<Line>,
    /// What says that it is true: a link, or the id of a decision; none where only the members can read it.
    pub source: Option<Line>,
    /// How often it was shown.
    pub shown: Shown,
}

/// What brings a note up by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trigger {
    /// What happens.
    pub on: On,
    /// The words it holds, all of them; of each the forms, any of which does.
    pub words: Vec<Vec<Line>>,
    /// The words it holds none of.
    pub lacks: Vec<Line>,
    /// The words the answered command held, in the same way.
    pub command: Vec<Vec<Line>>,
}

/// The question that finds a note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// The topic it stands under.
    pub topic: Line,
    /// The question.
    pub question: Line,
}

/// How often a note was shown by itself. What a question found is not counted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    /// How many times.
    pub times: usize,
    /// To how many members.
    pub members: usize,
    /// When it was last.
    pub last: Option<At>,
}

/// The `page.notes` route's handler.
pub struct LiveNotes {
    /// The store, for the notes.
    pub store: Arc<ReadStore>,
    /// The members.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
    /// The log of the showings.
    pub shown: PathBuf,
}

impl Serves for LiveNotes {
    type Route = NotesRoute;
    type Error = Refusal;

    /// The live notes. One that names what the list holds, in a field the page does not show too, is missing.
    fn serve(&self, (): ()) -> Result<Learned, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let (notes, lost) = Notes::readable(&NoteLine::log_text(&*self.store)?);
        let shown = Showings::at(&self.shown).map_err(|error| {
            Refusal::new(format!("{}: {error}", self.shown.display()))
        })?;
        let mut of: HashMap<NoteId, Vec<Showing>> = HashMap::new();
        for showing in shown.shown {
            of.entry(showing.note).or_default().push(showing);
        }
        let live = notes.live().filter(|note| !reader.holds(note));
        Ok(Learned {
            waiting: notes.waiting().filter(|note| !reader.holds(note)).count(),
            unread: lost.len() + shown.unread,
            notes: live
                .filter_map(|note| {
                    reader
                        .note(note, of.get(&note.note.id).map_or(&[][..], Vec::as_slice))
                })
                .collect(),
        })
    }
}

impl From<&[Showing]> for Shown {
    fn from(showings: &[Showing]) -> Shown {
        let members: BTreeSet<&str> = showings
            .iter()
            .map(|showing| showing.member.as_str())
            .collect();
        Shown {
            times: showings.len(),
            members: members.len(),
            last: showings.iter().map(|showing| showing.at).max(),
        }
    }
}

impl Reader {
    /// Whether `standing` names what the page never shows.
    fn holds(&self, standing: &Standing) -> bool {
        let note = &standing.note;
        let named = note.form.names();
        let topic = standing
            .topic()
            .into_iter()
            .flat_map(|topic| [&topic.topic, &topic.question]);
        let whole = named
            .iter()
            .chain(topic)
            .chain(&note.task)
            .map(String::as_str);
        self.screen.names(whole, &note.form.repos())
    }

    /// `standing` as the page shows it; none where one of its texts is held.
    fn note(&self, standing: &Standing, showings: &[Showing]) -> Option<LiveNote> {
        let note = &standing.note;
        let repos = note.form.repos();
        let lines = |texts: &[String]| {
            texts
                .iter()
                .map(|text| self.line(text, &repos))
                .collect::<Option<Vec<_>>>()
        };
        let words = |words: &[AnyOf]| {
            words
                .iter()
                .map(|word| lines(word.forms()))
                .collect::<Option<Vec<_>>>()
        };
        let event = match standing.event() {
            Some(event) => Some(Trigger {
                on: event.on,
                words: words(&event.has)?,
                lacks: lines(&event.lacks)?,
                command: words(&event.command)?,
            }),
            None => None,
        };
        let question = match standing.topic() {
            Some(Topic { topic, question }) => Some(Question {
                topic: self.line(topic, &repos)?,
                question: self.line(question, &repos)?,
            }),
            None => None,
        };
        // None where the text is held, `Some(None)` where there is none.
        let maybe = |text: Option<&str>| {
            text.map_or(Some(None), |text| self.line(text, &repos).map(Some))
        };
        Some(LiveNote {
            id: note.id,
            text: self.line(&note.form.text.to_string(), &repos)?,
            by: note.by.parse().ok(),
            since: standing.moved.as_ref().map_or(note.at, |moved| moved.at),
            repositories: lines(&note.form.repositories)?,
            roles: lines(&note.form.roles)?,
            event,
            question,
            program: maybe(
                note.form
                    .program
                    .as_ref()
                    .map(|program| program.does.as_str()),
            )?,
            learned_in: maybe(note.form.learned_in.as_deref())?,
            source: maybe(note.form.source.found_at(note.at).as_deref())?,
            shown: showings.into(),
        })
    }
}
