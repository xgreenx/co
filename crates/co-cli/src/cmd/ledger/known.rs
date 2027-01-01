//! The notes part of `co recall`: the live notes nearest to a question, by their words and by their meaning, and the
//! topics of those for the roles of the member who asks.

use std::fmt;

use co_core::{
    HookRoom,
    Refusal,
    Repo,
};
use co_ledger::notes::{
    Line,
    Notes,
    Source,
    Standing,
};
use co_memory::{
    Backend,
    Passage,
    Search,
    SearchError,
    SearchFiles,
};
use co_store::{
    called::called,
    log::LogRow as _,
    roster::{
        Directory,
        Roster,
        Session,
    },
    store::ReadStore,
};

/// The folder that keeps the notes' vectors, in the home's cache.
pub(crate) const VECTORS: &str = "co/notes";
/// What a member does next where no note shares enough words with a question.
const AGAIN: &str = "Ask it in other words, or see `co recall --topics`.";
/// What stands above the notes that stand as one line each.
const NOTES: &str = "notes of members that may fit, each by its first sentence; `co recall <its id>` prints it whole:";
/// How a member sends back a note that stands whole, once below them all.
const WRONG: &str = "A note here is wrong or out of date? `co note recheck <its id> --because \"<what is wrong>\"`: nobody \
                     is shown it until it is judged again.";
/// What stands before the topics a session starts with.
const TOPICS: &str = "Members before you left notes: how things here behave, what was decided, what went wrong. Ask \
                      them with `co recall \"<one question, a full sentence>\"` before a step where you would guess a \
                      rule, a value or how something behaves, and after a result you did not expect. Where the code or \
                      a decision says otherwise, that wins. They are about:";

/// What the notes say to a question.
#[derive(Debug, Default)]
pub(crate) struct Answered {
    /// The notes that fit, a line for each and whole where the question is its id; else that none fits, and nothing while
    /// there is no note.
    pub text: String,
    /// Whether one fits.
    pub fits: bool,
}

/// The live notes, and the roles of the member who asks.
pub(crate) struct Known {
    notes: Notes,
    roles: Vec<String>,
    files: SearchFiles,
}

impl Known {
    /// The store's notes for the member of `session`, searched by meaning with the model of `files`. A line of the log that does not read is left out, logged.
    pub(crate) fn of(
        store: &ReadStore,
        session: &Session,
        files: SearchFiles,
    ) -> Result<Known, Refusal> {
        let (notes, unread) = Notes::readable(&Line::log_text(store)?);
        for error in unread {
            tracing::warn!(%error, "a note did not read");
        }
        let roles = match Roster::of(store)?.by_session(&session.id) {
            Some(member) => vec![member.role.clone()],
            None => {
                let directory = Directory::load(store)?;
                let held = directory
                    .member(session)
                    .map(|member| directory.held_by(member));
                held.into_iter().flatten().map(str::to_owned).collect()
            }
        };
        Ok(Known {
            notes,
            roles,
            files,
        })
    }

    /// Whether `question` holds the ids of live notes and nothing else, so that no record answers it.
    pub(crate) fn asks_notes(&self, question: &str) -> bool {
        self.notes.asks_notes(question)
    }

    /// The live notes that may answer `question`, whoever asks, nearest first; with `repo`, those of that repository alone.
    /// Each stands as its id and its first sentence, and one that the question names whole, with its roles, its places and
    /// its source. Ordered by words and by meaning; by words where the model is missing or does not run.
    pub(crate) fn answer(&self, question: &str, repo: Option<&Repo>) -> Answered {
        let about = |standing: &&Standing| {
            repo.is_none_or(|repo| {
                standing.note.places().any(|place| place == repo.as_str())
            })
        };
        let mut seen = self.notes.answering(question);
        seen.retain(about);
        let by_id = Notes::asks_ids(question);
        if !by_id && seen.len() > 1 && self.files.stands() {
            match Self::meant(&seen, question, &self.files) {
                Ok(near) => seen = near,
                Err(error) => {
                    tracing::warn!(%error, "the notes were searched by words alone");
                }
            }
        }
        if seen.is_empty() {
            let on = repo.map_or_else(String::new, |repo| format!(" about {repo}"));
            let text = match self.notes.live().next() {
                None => String::new(),
                Some(_) if by_id => format!("No note{on} names it.\n"),
                Some(_) => format!("No note{on} shares two words with this. {AGAIN}\n"),
            };
            return Answered { text, fits: false };
        }
        let (named, near): (Vec<_>, Vec<_>) = seen
            .into_iter()
            .partition(|standing| Notes::asks_for(question, standing.note.id));
        let mut parts = Vec::new();
        if !named.is_empty() {
            let whole: String = named
                .into_iter()
                .map(|standing| Entry(standing).to_string())
                .collect();
            parts.push(format!("{whole}\n{WRONG}\n"));
        }
        if !near.is_empty() {
            let lines = near.into_iter().map(|Standing { note, .. }| {
                format!("{} {}\n", note.id, note.form.text.first_sentence())
            });
            parts.push(format!("{NOTES}\n{}", lines.collect::<String>()));
        }
        Answered {
            text: parts.join("\n"),
            fits: true,
        }
    }

    /// The notes of `seen` by how near they are to `question` in words and in meaning, best first.
    fn meant<'n>(
        seen: &[&'n Standing],
        question: &str,
        files: &SearchFiles,
    ) -> Result<Vec<&'n Standing>, SearchError> {
        let passages: Vec<Passage> = seen
            .iter()
            .enumerate()
            .map(|(number, standing)| Passage {
                number,
                text: standing.searched(),
            })
            .collect();
        let backend = if cfg!(target_os = "macos") {
            Backend::Metal
        } else {
            Backend::Cpu
        };
        let search = Search::open(&passages, files, backend)?;
        let found = search.search(&[question.to_owned()], seen.len())?;
        let places = found.iter().flat_map(|ranked| &ranked.0);
        Ok(places
            .filter_map(|scored| seen.get(scored.number).copied())
            .collect())
    }

    /// The topics the member may ask, as a session's start prints them, within one hook's output; empty when there are
    /// none.
    pub(crate) fn topics(&self) -> String {
        let roles: Vec<&str> = self.roles.iter().map(String::as_str).collect();
        let topics = self.notes.topics(&roles);
        if topics.is_empty() {
            return String::new();
        }
        let mut room = HookRoom::hook();
        room.take(&format!("{TOPICS}\n\n\n"));
        format!("{TOPICS}\n\n{}\n", topics.within(room))
    }
}

/// A note as an answer prints it: its roles, its places and its text on one line, its source on the next.
struct Entry<'n>(&'n Standing);

impl fmt::Display for Entry<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Entry(Standing { note, .. }) = self;
        write!(f, "{} ", note.id)?;
        if !note.form.roles.is_empty() {
            let roles: Vec<String> = note
                .form
                .roles
                .iter()
                .map(|role| called(role).to_string())
                .collect();
            write!(f, "({}) ", roles.join(", "))?;
        }
        let places: Vec<&str> = note.places().collect();
        if !places.is_empty() {
            write!(f, "[{}] ", places.join(", "))?;
        }
        writeln!(
            f,
            "{}\n  source: {}",
            note.form.text,
            Shown(&note.form.source)
        )
    }
}

/// A note's source as an answer names it: what to open, and the words that stand there.
struct Shown<'s>(&'s Source);

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Source::Decision { id } => write!(f, "{id}"),
            Source::Ruling { id } => write!(f, "{id}, docs/decisions.md"),
            Source::Message { id, quote } => write!(f, "{id}: {quote:?}"),
            Source::File {
                repository,
                path,
                quote,
            } => write!(f, "{path} in {repository}: {quote:?}"),
            Source::Pull { link, quote } => write!(f, "{link}: {quote:?}"),
            Source::Session(place) => write!(
                f,
                "session {}, entry {}: {:?}",
                place.session, place.entry, place.quote
            ),
        }
    }
}
