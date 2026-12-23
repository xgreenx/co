//! The notes part of `co recall`: the live notes nearest to a question, by their words and by their meaning, and the
//! topics of those for the roles of the member who asks.

use std::fmt::{self, Write as _};

use co_core::{Home, HookRoom, Repo};
use co_ledger::notes::{LOG, Notes, Source, Standing};
use co_memory::{Backend, FactId, Passage, PassageOf, Search, SearchError, SearchFiles, Searcher as _};
use co_store::roster::{Directory, Roster, Session};
use co_store::store::Store;

use crate::cmd::ledger::LedgerError;

/// The folder that keeps the notes' vectors, under a home.
const VECTORS: &str = ".cache/co/notes";
/// What a member does next where no note shares enough words with a question.
const AGAIN: &str = "Ask it in other words, or see `co recall --topics`.";
/// What stands before the topics a session starts with.
const TOPICS: &str = "Members before you left notes: how things here behave, what was decided, what went wrong. Ask \
                      them with `co recall \"<one question, a full sentence>\"` before a step where you would guess a \
                      rule, a value or how something behaves, and after a result you did not expect. Where the code or \
                      a decision says otherwise, that wins. They are about:";

/// The live notes, and the roles of the member who asks.
pub struct Known<'k> {
    notes: Notes,
    roles: Vec<String>,
    home: &'k Home,
}

impl<'k> Known<'k> {
    /// The store's notes for the member of `session`. A line of the log that does not read is left out, logged.
    pub fn of(store: &Store, session: &Session, home: &'k Home) -> Result<Known<'k>, LedgerError> {
        let (notes, unread) = Notes::readable(&LOG.text(store)?);
        for error in unread {
            tracing::warn!(%error, "a note did not read");
        }
        let roles = match Roster::of(store)?.by_session(&session.id) {
            Some(member) => vec![member.role.clone()],
            None => {
                let directory = Directory::load(store)?;
                let held = directory.member(session).map(|member| directory.held_by(member));
                held.into_iter().flatten().map(str::to_owned).collect()
            }
        };
        Ok(Known { notes, roles, home })
    }

    /// The `limit` notes nearest to `question` of those that may answer it, whoever asks, each with its roles, its
    /// places and its source; with `repo`, those of that repository alone. By words and by meaning; by words where the
    /// model is missing or does not run. One line where none answers, and nothing while no note is live. An
    /// empty line ends it.
    pub fn answer(&self, question: &str, limit: usize, repo: Option<&Repo>) -> String {
        let about =
            |standing: &&Standing| repo.is_none_or(|repo| standing.note.places().any(|place| place == repo.as_str()));
        let mut seen = self.notes.answering(question);
        seen.retain(about);
        let files = SearchFiles::of(self.home, &self.home.path().join(VECTORS));
        let meant = (!seen.is_empty() && files.model.is_dir()).then(|| Self::meant(&seen, question, limit, &files));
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
        let mut text = String::new();
        for Standing { note, .. } in near {
            let source = Shown(&note.form.source);
            let roles = match note.form.roles.as_slice() {
                [] => String::new(),
                roles => format!("({}) ", roles.join(", ")),
            };
            let places: Vec<&str> = note.places().collect();
            let about = match places.as_slice() {
                [] => String::new(),
                places => format!("[{}] ", places.join(", ")),
            };
            writeln!(text, "{} {roles}{about}{}\n  source: {source}", note.id, note.form.text).ok();
        }
        match (text.is_empty(), self.notes.live().next()) {
            (true, None) => text,
            (true, Some(_)) => {
                let on = repo.map_or_else(String::new, |repo| format!(" about {repo}"));
                match Notes::asks_ids(question) {
                    true => format!("No note{on} names it.\n\n"),
                    false => format!("No note{on} shares two words with this. {AGAIN}\n\n"),
                }
            }
            (false, _) => format!("notes of members, nearest first; one that does not answer is no answer:\n{text}\n"),
        }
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
            .zip(0..)
            .map(|(standing, place)| Passage {
                of: PassageOf::Fact(FactId(place)),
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
            .filter_map(|scored| seen.get(scored.fact.0 as usize).copied())
            .collect())
    }

    /// The topics the member may ask, as a session's start prints them, within one hook's output; empty when there are
    /// none.
    pub fn topics(&self) -> String {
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
            Source::Session(place) => write!(f, "session {}, entry {}: {:?}", place.session, place.entry, place.quote),
        }
    }
}
