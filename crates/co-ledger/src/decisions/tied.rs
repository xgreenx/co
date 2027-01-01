//! The link from a decision that somebody recorded from a copy to the message that it was copied from.

use co_core::{
    At,
    DecisionId,
    OneLine as _,
    Refusal,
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
    /// By how many characters the owner's own words in it are longer than the line that copies them.
    pub longer: usize,
}

impl Tie {
    /// That to `message`, whose words `line` copies.
    pub fn of(message: &Message, line: &str) -> Tie {
        let length = |text: &str| text.one_line().chars().count();
        Tie {
            message: message.id.clone(),
            session: message.session.clone(),
            sent: message.at,
            longer: length(&message.own()).saturating_sub(length(line)),
        }
    }
}

impl Message {
    /// Its text with each part that none of `lines`, which copy it, holds between marks.
    pub fn beyond(&self, lines: &[String]) -> String {
        let own = pasted::blanked(&self.text);
        let copied = lines.iter().flat_map(|line| match found(&own, line) {
            Some(whole) => vec![whole],
            None => sentences(line)
                .filter_map(|sentence| found(&own, &line[sentence]))
                .collect(),
        });
        let mut from = 0;
        let mut beyond = Vec::new();
        let end = self.text.len()..self.text.len();
        for copied in joined(copied.collect()).into_iter().chain([end]) {
            beyond.push(from..copied.start);
            from = copied.end;
        }
        let [before, after] = MARKS;
        let mut marked = self.text.clone();
        for part in beyond.into_iter().rev() {
            let text = &self.text[part.clone()];
            if !text.chars().any(char::is_alphanumeric) {
                continue;
            }
            let start = part.start + text.len() - text.trim_start().len();
            let end = part.start + text.trim_end().len();
            marked.insert_str(end, after);
            marked.insert_str(start, before);
        }
        marked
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

    /// The line that says, signed `signature`, that `message` is the wrong one for decision `id`, which no later look ties again;
    /// none where that was said before. Refused where the decision is not tied to it.
    pub fn untie(
        &self,
        id: DecisionId,
        message: &EntryId,
        signature: Signature<'_>,
    ) -> Result<Option<Line>, Refusal> {
        if self.untied.contains(&id) {
            return Ok(None);
        }
        if self.tied.get(&id).is_none_or(|tie| tie.message != *message) {
            return Err(Refusal::new(format!("{id} is not tied to {message}")));
        }
        Ok(Some(Line {
            v: Version,
            row: Row::Untied {
                id,
                message: message.clone(),
                by: signature.by.to_owned(),
                at: signature.at,
            },
        }))
    }
}
