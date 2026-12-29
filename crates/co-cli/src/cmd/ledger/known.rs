//! The notes part of `co recall`: the shown notes nearest to a question, by their words and by their meaning, and the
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
/// How a member sends back a note of the answer, once below them all.
const WRONG: &str = "A note here is wrong or out of date? `co note recheck <its id> --because \"<what is wrong>\"`: nobody \
                     is shown it until it is judged again.";
/// What stands before the topics a session starts with.
const TOPICS: &str = "Members before you left notes: how things here behave, what was decided, what went wrong. Ask \
                      them with `co recall \"<one question, a full sentence>\"` before a step where you would guess a \
                      rule, a value or how something behaves, and after a result you did not expect. Where the code or \
                      a decision says otherwise, that wins. They are about:";

/// What the notes say to a question, in two parts: the decisions stand between them, so a reader who cuts the output after
/// a few lines still holds the best of each.
#[derive(Debug, Default)]
pub(crate) struct Answered {
    /// The nearest note, with an empty line after it; empty where none answers.
    pub nearest: String,
    /// The other notes and how to send one back, or that none answers, after an empty line; empty where there is nothing
    /// to say.
    pub rest: String,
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

    /// The `limit` notes nearest to `question` of those that may answer it, whoever asks, each with its roles, its
    /// places and its source; with `repo`, those of that repository alone. By words and by meaning; by words where the
    /// model is missing or does not run. One line where none answers, and nothing while no note is shown.
    pub(crate) fn answer(
        &self,
        question: &str,
        limit: usize,
        repo: Option<&Repo>,
    ) -> Answered {
        let about = |standing: &&Standing| {
            repo.is_none_or(|repo| {
                standing.note.places().any(|place| place == repo.as_str())
            })
        };
        let mut seen = self.notes.answering(question);
        seen.retain(about);
        let meant = (!seen.is_empty() && self.files.stands())
            .then(|| Self::meant(&seen, question, limit, &self.files));
        let near = match meant {
            Some(Ok(near)) => near,
            unmeant => {
                if let Some(Err(error)) = unmeant {
                    tracing::warn!(%error, "the notes were searched by words alone");
                }
                seen.truncate(limit);
                seen
            }
        };
        let mut answered = Answered::default();
        match near.split_first() {
            Some((nearest, more)) => {
                answered.nearest = format!(
                    "the nearest note of members; it may not answer:\n{}\n",
                    Entry(nearest)
                );
                if !more.is_empty() {
                    let more: String = more
                        .iter()
                        .map(|standing| Entry(standing).to_string())
                        .collect();
                    answered.rest =
                        format!("\nmore notes of members, nearest first:\n{more}");
                }
                answered.rest.push_str(&format!("\n{WRONG}\n"));
            }
            None if self.notes.shown().next().is_some() => {
                let on = repo.map_or_else(String::new, |repo| format!(" about {repo}"));
                answered.rest = match Notes::asks_ids(question) {
                    true => format!("\nNo note{on} names it.\n"),
                    false => {
                        format!("\nNo note{on} shares two words with this. {AGAIN}\n")
                    }
                };
            }
            None => {}
        }
        answered
    }

    /// The notes of `seen` nearest to `question` by words and by meaning, best first.
    fn meant<'n>(
        seen: &[&'n Standing],
        question: &str,
        limit: usize,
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
        let found = search.search(&[question.to_owned()], limit)?;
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
