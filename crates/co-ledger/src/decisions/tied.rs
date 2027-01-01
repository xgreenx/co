//! The link from a decision that somebody recorded from a copy to the message that it was copied from.

use std::ops::Range;

use co_core::{
    At,
    DecisionId,
    OneLine as _,
    pasted,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Decision,
    EntryId,
    Ledger,
    Line,
    Message,
    Row,
    message::joined,
    own_words::MARKS,
    point::{
        found,
        sentences,
    },
};
use crate::{
    log::Version,
    signature::Signature,
};

/// The message that a copied decision was found to stand on. It holds no text of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tie {
    /// The message.
    pub message: EntryId,
    /// The conversation, by the uuid that names its transcript.
    pub session: String,
    /// When it was sent.
    pub sent: At,
    /// How many characters of the owner's own words in it the copies lack.
    pub longer: usize,
}

impl Tie {
    /// That to `message`, which `copies` were taken from.
    pub fn of(message: &Message, copies: &[String]) -> Tie {
        let own = pasted::blanked(&message.text);
        let lacks = message.lacking(copies).into_iter();
        Tie {
            message: message.id.clone(),
            session: message.session.clone(),
            sent: message.at,
            longer: lacks.map(|part| own[part].one_line().chars().count()).sum(),
        }
    }
}

impl Message {
    /// Where the parts of its text stand that none of `copies` holds, in its order: what was pasted is always among them.
    fn lacking(&self, copies: &[String]) -> Vec<Range<usize>> {
        let own = pasted::blanked(&self.text);
        let copied = copies.iter().flat_map(|copy| match found(&own, copy) {
            Some(whole) => vec![whole],
            None => sentences(copy)
                .filter_map(|sentence| found(&own, &copy[sentence]))
                .collect(),
        });
        // A copy runs over what was pasted between its words.
        let mut lacking: Vec<Range<usize>> = pasted::blocks(&self.text).collect();
        let mut from = 0;
        let end = self.text.len()..self.text.len();
        for copied in joined(copied.collect()).into_iter().chain([end]) {
            lacking.push(from..copied.start);
            from = copied.end;
        }
        let parts = joined(lacking).into_iter().filter_map(|part| {
            let text = &self.text[part.clone()];
            let start = part.start + text.len() - text.trim_start().len();
            let end = part.start + text.trim_end().len();
            text.chars()
                .any(char::is_alphanumeric)
                .then_some(start..end)
        });
        parts.collect()
    }

    /// Its text with each part that none of `copies` holds between marks.
    pub fn beyond(&self, copies: &[String]) -> String {
        let [before, after] = MARKS;
        let mut marked = self.text.clone();
        for Range { start, end } in self.lacking(copies).into_iter().rev() {
            marked.insert_str(end, after);
            marked.insert_str(start, before);
        }
        marked
    }

    /// Whether `marked` is its whole text, wherever marks stand in it.
    pub fn is_whole_in(&self, marked: &str) -> bool {
        let bare = |text: &str| {
            MARKS
                .iter()
                .fold(text.to_owned(), |text, mark| text.replace(mark, ""))
        };
        bare(&self.text) == bare(marked)
    }
}

impl Ledger {
    /// The id of the message that `decision` stands on, whether the log keeps its text or not.
    pub fn entry_of<'l>(&'l self, decision: &'l Decision) -> Option<&'l EntryId> {
        let tied = || self.tied.get(&decision.id).map(|tie| &tie.message);
        decision.message.as_ref().or_else(tied)
    }

    /// The decisions that somebody recorded from a copy and that are tied to no message, without those whose message was called
    /// the wrong one.
    pub fn copied(&self) -> Vec<&Decision> {
        let mut copied: Vec<&Decision> = self.every().into_values().collect();
        copied.retain(|decision| self.is_copied(decision));
        copied
    }

    /// Whether the log keeps the message `id`.
    pub fn keeps(&self, id: &EntryId) -> bool {
        self.messages.contains_key(id)
    }

    fn is_copied(&self, decision: &Decision) -> bool {
        decision.word.is_none()
            && self.entry_of(decision).is_none()
            && !self.untied.contains(&decision.id)
    }

    /// Each decision tied to a message that says more than its line, where the log does not keep that, with the tie.
    pub fn shortened(&self) -> impl Iterator<Item = (&Decision, &Tie)> {
        self.tied.iter().filter_map(|(id, tie)| {
            let is_short = tie.longer > 0 && !self.keeps(&tie.message);
            let decision = self.recorded(*id)?;
            is_short.then_some((decision, tie))
        })
    }

    /// The line that ties decision `id` to the message of `tie`, signed `signature`; none where it is no copy, or not any more.
    pub fn tie(
        &self,
        id: DecisionId,
        tie: Tie,
        signature: Signature<'_>,
    ) -> Option<Line> {
        let copied = self.recorded(id).filter(|one| self.is_copied(one))?;
        Some(Line {
            v: Version,
            row: Row::Tied {
                id: copied.id,
                to: tie,
                by: signature.by.to_owned(),
                at: signature.at,
            },
        })
    }

    /// Each decision that is tied to `message`, with the line that says, signed `signature`, that it is the wrong one: no later
    /// look ties the decision again.
    pub fn untie(
        &self,
        message: &EntryId,
        signature: Signature<'_>,
    ) -> Vec<(DecisionId, Line)> {
        let tied = self.tied.iter().filter(|(_, tie)| tie.message == *message);
        let untied = tied.map(|(&id, tie)| {
            let row = Row::Untied {
                id,
                message: tie.message.clone(),
                by: signature.by.to_owned(),
                at: signature.at,
            };
            (id, Line { v: Version, row })
        });
        untied.collect()
    }
}
