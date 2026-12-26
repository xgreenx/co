//! What shows that the owner said the words a hold or a lift stands on.

use std::{
    collections::BTreeSet,
    time::SystemTime,
};

use co_core::{
    At,
    OneLine as _,
    Refusal,
    WordId,
    company::OWNER,
};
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
        /// The owner said them before this moment: a later prompt that holds them too is another word.
        before: Timestamp,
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
        /// What a person typed into the manager's own session, which tells when a hold on a prompt was said; empty where
        /// nobody read it, and such a hold counts from its line.
        prompts: &'p [Prompted],
    },
}

/// The holds that no lift has ended: a word that lifts was said after the newest of each kind.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Unlifted {
    /// The prompt or the word each stands on, and when it was written.
    holds: Vec<(String, At)>,
}

impl Unlifted {
    /// Counts `hold` in.
    pub(crate) fn add(&mut self, hold: &Hold) {
        self.holds.push((hold.entry.clone(), hold.at));
    }

    /// The newest one's word. Its number says when it was said; its line may be written long after.
    fn word(&self) -> Option<WordId> {
        self.holds
            .iter()
            .filter_map(|(entry, _)| entry.parse().ok())
            .max()
    }

    /// When the newest one on a prompt was written.
    fn prompt(&self) -> Option<Timestamp> {
        self.prompts()
            .map(|(_, written)| Timestamp::from(*written))
            .max()
    }

    /// When the owner said the last one on a prompt, as `typed` tells it.
    fn prompt_said(&self, typed: &[Prompted]) -> Option<Timestamp> {
        self.prompts().map(|hold| Unlifted::said(hold, typed)).max()
    }

    /// When the owner said the last of them, as `typed` tells it.
    fn last_said(&self, typed: &[Prompted]) -> Option<Timestamp> {
        self.holds
            .iter()
            .map(|hold| Unlifted::said(hold, typed))
            .max()
    }

    /// Those on a prompt.
    fn prompts(&self) -> impl Iterator<Item = &(String, At)> {
        self.holds
            .iter()
            .filter(|(entry, _)| entry.parse::<WordId>().is_err())
    }

    /// When the owner said a hold: the time of its prompt, or of its line where `typed` has no such prompt.
    fn said((entry, written): &(String, At), typed: &[Prompted]) -> Timestamp {
        let prompt = typed.iter().find(|prompt| prompt.uuid == *entry);
        let said = prompt.and_then(|prompt| Timestamp::try_from(prompt.at).ok());
        said.unwrap_or_else(|| Timestamp::from(*written))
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
            Proof::Prompt { typed, .. } | Proof::Quoted { typed, .. } => {
                self.newest(typed.iter(), "")
            }
            Proof::Word { id, at, typed, .. } => Ok(Proof::word(*id, *at, typed)),
        }
    }

    /// The words, said after `hold` was written and in none of `lifts`; a word is said after each of `unlifted`.
    pub(crate) fn after_hold(
        &self,
        hold: &Hold,
        unlifted: &Unlifted,
        lifts: &BTreeSet<String>,
    ) -> Result<Proven, Refusal> {
        match self {
            Proof::Word { id, .. } => {
                self.after_word(*id, unlifted.word(), unlifted.prompt(), lifts)
            }
            Proof::Prompt { .. } | Proof::Quoted { .. } => {
                self.after(Timestamp::from(hold.at), "hold", lifts)
            }
        }
    }

    /// The words that let rows go on beside `hold`, said after the words of each of `unlifted` and in none of `lifts`. A
    /// hold may be written down long after its words, and what the owner said in between counts.
    pub(crate) fn letting(
        &self,
        hold: &Hold,
        unlifted: &Unlifted,
        lifts: &BTreeSet<String>,
    ) -> Result<Proven, Refusal> {
        match self {
            Proof::Word { id, prompts, .. } => self.after_word(
                *id,
                unlifted.word(),
                unlifted.prompt_said(prompts),
                lifts,
            ),
            Proof::Prompt { typed, .. } | Proof::Quoted { typed, .. } => {
                let since = unlifted
                    .last_said(typed)
                    .unwrap_or_else(|| Timestamp::from(hold.at));
                self.after(since, "hold", lifts)
            }
        }
    }

    /// The word `id`, said after the word `held`, which holds, and after `began`, when a hold on a prompt did.
    fn after_word(
        &self,
        id: WordId,
        held: Option<WordId>,
        began: Option<Timestamp>,
        lifts: &BTreeSet<String>,
    ) -> Result<Proven, Refusal> {
        if let Some(held) = held.filter(|held| id <= *held) {
            return Err(Refusal::new(format!(
                "{id} was not said after {held}, which holds all work: a word lifts only what began before it"
            )));
        }
        self.after(began.unwrap_or(Timestamp::MIN), "hold", lifts)
    }

    /// The words, said after `since` and in none of `lifts`, the prompts and words that ended a hold or a stop before;
    /// `what` names what they end.
    pub(crate) fn after(
        &self,
        since: Timestamp,
        what: &str,
        lifts: &BTreeSet<String>,
    ) -> Result<Proven, Refusal> {
        let began = since.strftime("%Y-%m-%d %H:%M:%S");
        match self {
            Proof::Prompt { typed, .. } | Proof::Quoted { typed, .. } => {
                let start = SystemTime::from(since);
                let left = typed
                    .iter()
                    .filter(|prompt| prompt.at > start && !lifts.contains(&prompt.uuid));
                self.newest(left, &format!(" after {began} UTC that lifted no {what}"))
            }
            Proof::Word { id, at, .. } if Timestamp::from(*at) <= since => {
                Err(Refusal::new(format!(
                    "{id} was said at {at}, and the {what} began at {began} UTC: a word lifts only what began before it"
                )))
            }
            Proof::Word { id, at, typed, .. } => Proof::unused(*id, *at, typed, lifts),
        }
    }

    /// The word `id`, where it is in none of `lifts`.
    fn unused(
        id: WordId,
        at: At,
        typed: &str,
        lifts: &BTreeSet<String>,
    ) -> Result<Proven, Refusal> {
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
    fn newest<'t>(
        &self,
        typed: impl DoubleEndedIterator<Item = &'t Prompted>,
        which: &str,
    ) -> Result<Proven, Refusal> {
        let says = |prompt: &&Prompted| match self {
            Proof::Prompt { words, .. } => prompt.says(words),
            Proof::Quoted { words, before, .. } => {
                prompt.at < SystemTime::from(*before) && prompt.quotes(words)
            }
            Proof::Word { .. } => false,
        };
        let prompt = typed.rev().find(says).ok_or_else(|| {
            Refusal::new(match self {
                Proof::Quoted { before, .. } => format!(
                    "no prompt a person typed into your session{which} holds the words of that decision, said before \
                     {} UTC",
                    before.strftime("%Y-%m-%d %H:%M:%S")
                ),
                Proof::Prompt { .. } | Proof::Word { .. } => format!(
                    "no prompt a person typed into your session{which} holds exactly these words: give the whole of \
                     {OWNER}'s message, without what the app put around it"
                ),
            })
        })?;
        let at = Timestamp::try_from(prompt.at).map_err(|error| {
            Refusal::new(format!("the prompt's time does not read: {error}"))
        })?;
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
