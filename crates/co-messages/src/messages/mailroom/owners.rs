//! The owner's words in the log: where the ask of each lies, who may answer it, and what its answer ends.

use std::collections::BTreeSet;

use co_core::{
    At,
    WATCHER,
    WordId,
};
use co_store::action::Action;

use super::{
    Mailroom,
    MailroomError,
};
use crate::messages::{
    record::{
        MessageId,
        Record,
    },
    taken::Taken,
};

/// Who answers a word in a member's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Instead {
    /// This session gave the one answer.
    Answered(String),
    /// Whoever works on what lies at this place, by session.
    Piece {
        /// The place.
        place: String,
        /// Who that is; none while nobody does.
        runner: Option<String>,
    },
    /// This session, which the word asks.
    Asked(String),
}

impl Mailroom {
    /// The one ask of `word` where it lies now, whoever it moved to since; none for a word that asks nobody.
    pub fn word_ask(&self, word: WordId) -> Option<MessageId> {
        let word = word.to_string();
        let mut sent = self.index.traffic.sent(&word);
        let first = sent.find(|id| self.asks_answer(*id))?;
        Some(self.awaited(first))
    }

    /// Whether nobody answered `word` yet, which asks for an answer.
    pub(crate) fn word_waits(&self, word: WordId) -> bool {
        self.word_ask(word).is_some_and(|ask| !self.answered(ask))
            && self.index.traffic.reached(&word.to_string()).is_empty()
    }

    /// Who answers `word` in the place of `member`; none where `member` may. The first answer is the only one, and its sender
    /// may say more. Before it, whoever works on a piece answers what lies there, and who read it there while nobody
    /// does. What lies with members is answered by them, by who read it at its piece before, and by `member` where it
    /// `stands_in` for each of them.
    pub(crate) fn answers_instead(
        &self,
        word: WordId,
        member: &str,
        stands_in: impl Fn(&str) -> bool,
    ) -> Result<Option<Instead>, MailroomError> {
        let traffic = &self.index.traffic;
        let key = word.to_string();
        let answers = traffic.reached(&key);
        if let Some(line) = answers.first().and_then(|first| self.line(*first)) {
            let by = line.message()?.sender;
            return Ok((by != member).then_some(Instead::Answered(by)));
        }
        let Some(ask) = self.word_ask(word) else {
            return Ok(None);
        };
        if let Some(place) = self.lies_at(ask) {
            let runner = self.reader(place);
            let may = match runner {
                Some(runner) => runner == member,
                None => traffic.received(member, ask),
            };
            return Ok((!may).then(|| Instead::Piece {
                place: place.to_owned(),
                runner: runner.map(str::to_owned),
            }));
        }
        let mut asked = traffic.sent(&key).filter(|id| self.asks_answer(*id));
        if traffic.received(member, ask) || asked.any(|id| traffic.received(member, id)) {
            return Ok(None);
        }
        let mut holders = self.holders(ask);
        Ok(holders
            .find(|one| !stands_in(one))
            .map(|one| Instead::Asked(one.to_owned())))
    }

    /// The addresses at which the ask `id` is open.
    fn holders(&self, id: MessageId) -> impl Iterator<Item = &str> {
        let inboxes = self.index.inboxes.iter();
        inboxes
            .filter(move |(_, inbox)| inbox.ask(id).is_some())
            .map(|(address, _)| address.as_str())
    }

    /// What ends at `at` each ask of `word` that the answer of `member` leaves open, which itself ends `resolved`.
    pub(crate) fn ends_word(
        &self,
        word: WordId,
        member: &str,
        resolved: Option<MessageId>,
        at: At,
    ) -> Vec<Record> {
        let word = word.to_string();
        let sent = self.index.traffic.sent(&word);
        let asks: BTreeSet<MessageId> = sent
            .filter(|id| self.asks_answer(*id))
            .map(|id| self.awaited(id))
            .collect();
        let is_left = |id: &MessageId| {
            let ends = resolved == Some(*id);
            self.holders(*id)
                .any(|address| !ends || self.reader(address) != Some(member))
        };
        asks.into_iter()
            .filter(is_left)
            .map(|id| {
                Record::Taken(Taken {
                    id,
                    by: WATCHER.to_owned(),
                    to: word.clone(),
                    at,
                    acts: Vec::new(),
                    missed: Vec::new(),
                })
            })
            .collect()
    }

    /// Who has `action` or works on it, by session; none where nobody does.
    pub fn worker_of(&self, action: &Action) -> Option<&str> {
        self.runner(action).or_else(|| self.holder(action))
    }
}
