//! What shows that the owner said the words a hold or a lift stands on.

use std::collections::BTreeSet;
use std::time::SystemTime;

use co_core::company::OWNER;
use co_core::{At, OneLine as _, Refusal, WordId};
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
    /// Words of a prompt a person typed into the manager's own session, as a decision of the owner's quotes them.
    Quoted {
        /// The decision's words.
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

/// The newest holds that no lift has ended, one of each kind: a word that lifts was said after both.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Unlifted {
    /// When the newest one on a prompt was written.
    prompt: Option<At>,
    /// The newest one's word. Its number says when it was said; its line may be written long after.
    word: Option<WordId>,
}

impl Unlifted {
    /// Counts `hold` in.
    pub(crate) fn add(&mut self, hold: &Hold) {
        match hold.entry.parse() {
            Ok(word) => self.word = self.word.max(Some(word)),
            Err(_) => self.prompt = self.prompt.max(Some(hold.at)),
        }
    }
}

/// The owner's words, shown.
pub(crate) struct Proven {
    /// The prompt's id, or the word's number.
    pub entry: String,
    /// The words, one space between two.
    pub words: String,
    /// When the owner said them.
    pub at: At,
}

impl Proof<'_> {
    /// The words, whenever they were said.
    pub(crate) fn any(&self) -> Result<Proven, Refusal> {
        match self {
            Proof::Prompt { typed, .. } | Proof::Quoted { typed, .. } => self.newest(typed.iter(), ""),
            Proof::Word { id, at, typed } => Ok(Proof::word(*id, *at, typed)),
        }
    }

    /// The words, said after `hold` and in none of `lifts`; a word is said after each of `unlifted`.
    pub(crate) fn after_hold(
        &self,
        hold: &Hold,
        unlifted: Unlifted,
        lifts: &BTreeSet<String>,
    ) -> Result<Proven, Refusal> {
        let Proof::Word { id, at, typed } = self else {
            return self.after(Timestamp::from(hold.at), "hold", lifts);
        };
        if let Some(held) = unlifted.word.filter(|held| id <= held) {
            return Err(Refusal::new(format!(
                "{id} was not said after {held}, which holds all work: a word lifts only what began before it"
            )));
        }
        match unlifted.prompt {
            Some(began) => self.after(Timestamp::from(began), "hold", lifts),
            None => Proof::unused(*id, *at, typed, lifts),
        }
    }

    /// The words, said after `since` and in none of `lifts`, the prompts and words that ended a hold or a stop before;
    /// `what` names what they end.
    pub(crate) fn after(&self, since: Timestamp, what: &str, lifts: &BTreeSet<String>) -> Result<Proven, Refusal> {
        let began = since.strftime("%Y-%m-%d %H:%M:%S");
        match self {
            Proof::Prompt { typed, .. } | Proof::Quoted { typed, .. } => {
                let start = SystemTime::from(since);
                let left = typed
                    .iter()
                    .filter(|prompt| prompt.at > start && !lifts.contains(&prompt.uuid));
                self.newest(left, &format!(" after {began} UTC that lifted no {what}"))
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
            words: typed.one_line(),
            at,
        }
    }

    /// The newest prompt of `typed`, oldest first, that says the words: whole, or a decision's among others; `which` narrows
    /// the refusal's "your session".
    fn newest<'t>(&self, typed: impl DoubleEndedIterator<Item = &'t Prompted>, which: &str) -> Result<Proven, Refusal> {
        let says = |prompt: &&Prompted| match self {
            Proof::Prompt { words, .. } => prompt.says(words),
            Proof::Quoted { words, .. } => prompt.quotes(words),
            Proof::Word { .. } => false,
        };
        let prompt = typed.rev().find(says).ok_or_else(|| {
            Refusal::new(match self {
                Proof::Quoted { .. } => {
                    format!("no prompt a person typed into your session{which} holds the words of that decision")
                }
                Proof::Prompt { .. } | Proof::Word { .. } => format!(
                    "no prompt a person typed into your session{which} holds exactly these words: give the whole of \
                     {OWNER}'s message, without what the app put around it"
                ),
            })
        })?;
        let at = Timestamp::try_from(prompt.at)
            .map_err(|error| Refusal::new(format!("the prompt's time does not read: {error}")))?;
        let words = match self {
            Proof::Quoted { words, .. } => words.one_line(),
            Proof::Prompt { .. } | Proof::Word { .. } => prompt.words.clone(),
        };
        Ok(Proven {
            entry: prompt.uuid.clone(),
            words,
            at: At::exact(at),
        })
    }
}
