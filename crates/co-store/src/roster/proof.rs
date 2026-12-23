//! What shows that the owner said the words a hold or a lift stands on.

use std::collections::BTreeSet;
use std::time::SystemTime;

use co_core::company::OWNER;
use co_core::{At, Refusal, WordId};
use co_session::prompt::Prompted;
use jiff::Timestamp;

use super::Hold;

/// The owner's words for a hold or a lift, with what shows them.
#[derive(Clone, Copy)]
pub enum Proof<'p> {
    /// The whole of a prompt a person typed into the manager's own session.
    Prompt {
        /// The words, however their spaces fall.
        words: &'p str,
        /// What a person typed into that session, oldest first.
        typed: &'p [Prompted],
    },
    /// A word from the owner's page, read from the log of this Mac.
    Word {
        /// Its number.
        id: WordId,
        /// When the owner said it.
        at: At,
        /// What the owner typed, or the sentence of a form without text.
        typed: &'p str,
    },
}

/// The owner's words, shown.
pub(super) struct Proven {
    /// The prompt's id, or the word's number.
    pub entry: String,
    /// The words, one space between two.
    pub words: String,
    /// When the owner said them.
    pub at: At,
}

impl Proof<'_> {
    /// The words, whenever they were said.
    pub(super) fn any(&self) -> Result<Proven, Refusal> {
        match self {
            Proof::Prompt { words, typed } => Proof::newest(words, typed.iter(), ""),
            Proof::Word { id, at, typed } => Ok(Proof::word(*id, *at, typed)),
        }
    }

    /// The words, said after `hold` and in none of `lifts`. Of two words the numbers say which came first: a hold's
    /// moment is when its line was written, which may be long after its word was said.
    pub(super) fn after_hold(&self, hold: &Hold, lifts: &BTreeSet<String>) -> Result<Proven, Refusal> {
        match (self, hold.entry.parse::<WordId>()) {
            (Proof::Word { id, .. }, Ok(held)) if *id <= held => Err(Refusal::new(format!(
                "{id} was not said after {held}, which holds all work: a word lifts only what began before it"
            ))),
            (Proof::Word { id, at, typed }, Ok(_)) => Proof::unused(*id, *at, typed, lifts),
            (Proof::Word { .. }, Err(_)) | (Proof::Prompt { .. }, _) => {
                self.after(Timestamp::from(hold.at), "hold", lifts)
            }
        }
    }

    /// The words, said after `since` and in none of `lifts`, the prompts and words that ended a hold or a stop before;
    /// `what` names what they end.
    pub(super) fn after(&self, since: Timestamp, what: &str, lifts: &BTreeSet<String>) -> Result<Proven, Refusal> {
        let began = since.strftime("%Y-%m-%d %H:%M:%S");
        match self {
            Proof::Prompt { words, typed } => {
                let start = SystemTime::from(since);
                let left = typed
                    .iter()
                    .filter(|prompt| prompt.at > start && !lifts.contains(&prompt.uuid));
                Proof::newest(words, left, &format!(" after {began} UTC that lifted no {what}"))
            }
            Proof::Word { id, at, .. } if Timestamp::from(*at) <= since => Err(Refusal::new(format!(
                "{id} was said at {at}, and the {what} began at {began} UTC: a word lifts only what began before it"
            ))),
            Proof::Word { id, at, typed } => Proof::unused(*id, *at, typed, lifts),
        }
    }

    /// The word `id`, where it is in none of `lifts`.
    fn unused(id: WordId, at: At, typed: &str, lifts: &BTreeSet<String>) -> Result<Proven, Refusal> {
        match lifts.contains(&id.to_string()) {
            true => Err(Refusal::new(format!(
                "{id} has lifted a hold or a stop already: a word lifts once"
            ))),
            false => Ok(Proof::word(id, at, typed)),
        }
    }

    /// The word `id`, said at `at`, in which the owner typed `typed`.
    fn word(id: WordId, at: At, typed: &str) -> Proven {
        Proven {
            entry: id.to_string(),
            words: typed.split_whitespace().collect::<Vec<_>>().join(" "),
            at,
        }
    }

    /// The newest prompt of `typed`, oldest first, whose words are `words` whole; `which` narrows the refusal's "your
    /// session".
    fn newest<'t>(
        words: &str,
        typed: impl DoubleEndedIterator<Item = &'t Prompted>,
        which: &str,
    ) -> Result<Proven, Refusal> {
        let prompt = typed.rev().find(|prompt| prompt.says(words)).ok_or_else(|| {
            Refusal::new(format!(
                "no prompt a person typed into your session{which} holds exactly these words: give the whole of \
                 {OWNER}'s message, without what the app put around it"
            ))
        })?;
        let at = Timestamp::try_from(prompt.at).map_err(|e| Refusal::new(e.to_string()))?;
        Ok(Proven {
            entry: prompt.uuid.clone(),
            words: prompt.words.clone(),
            at: At::exact(at),
        })
    }
}
