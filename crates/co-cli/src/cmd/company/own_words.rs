//! The owner's whole words as a command prints them into a conversation: each message once.

use std::{
    collections::BTreeSet,
    slice,
};

use co_core::Refusal;
use co_ledger::decisions::OwnWords;
use co_review::reading::Printed;

use crate::{
    Company,
    Output,
    cmd::{
        hook::{
            long::Whole,
            post::Conversation,
            seen::Seen,
        },
        msg::Print as _,
    },
};

/// The characters of an output that stay free for what else its command prints.
const BESIDE: usize = 10_000;

/// The owner's words for one conversation, with what it holds of them already.
pub(crate) struct ToldOnce {
    words: OwnWords,
    has: BTreeSet<String>,
    room: usize,
    /// The list of what the conversation holds; none outside of one.
    seen: Option<Seen>,
}

impl ToldOnce {
    pub(crate) fn of(place: &Company<'_>, words: OwnWords) -> ToldOnce {
        let conversation = Conversation::of_env(place.env()).zip(place.home().ok());
        let seen = conversation.map(|(conversation, home)| Seen::of(home, &conversation));
        let has = seen.as_ref().map(|seen| {
            let bodies = words.bodies();
            let of_each = bodies.iter().map(|body| seen.has(slice::from_ref(body)));
            // One that it never held says nothing of the others.
            of_each.filter_map(Result::ok).flatten().collect()
        });
        let printed = Printed::of(place.env()).without(BESIDE);
        ToldOnce {
            words,
            has: has.unwrap_or_default(),
            room: printed.part(),
            seen,
        }
    }

    /// Prints them as a part that no hook cuts; nothing where there is none.
    pub(crate) fn print(&self, out: &mut dyn Output) -> Result<(), Refusal> {
        let told = self.words.told(&self.has, self.room).to_string();
        match told.is_empty() {
            true => Ok(()),
            false => out.print(Whole(told)),
        }
    }

    /// Writes down that the conversation holds them now.
    pub(crate) fn is_told(&self) {
        let bodies = self.words.told(&self.has, self.room).bodies();
        let new = bodies.iter().filter(|body| !self.has.contains(*body));
        if let Some(seen) = &self.seen
            && let Err(error) = seen.told(new.map(String::as_str))
        {
            tracing::warn!(%error, "the owner's words are not noted as told");
        }
    }
}
