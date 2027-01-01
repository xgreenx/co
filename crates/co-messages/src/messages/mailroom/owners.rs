//! The owner's words in the log: where the ask of each lies, who may answer it, and what its answer ends.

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
        Sent,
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

/// Why a word is not handed from its piece of work to the team lead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotHanded {
    /// It has gone to nobody yet.
    Unsent,
    /// The team lead or the managers are asked already.
    WithMembers,
    /// The owner has an answer.
    Answered,
    /// Somebody read it at its piece.
    Read {
        /// Who has the piece, by session; none while nobody does.
        by: Option<String>,
    },
    /// The team lead has the piece, by session.
    Leads(String),
}

impl Mailroom {
    /// The ask of `word` that the owner may hand to `lead`, with the piece of work where it waits: nobody has read it there, and
    /// somebody else than `lead` has the piece, or nobody.
    pub fn handed(
        &self,
        word: WordId,
        lead: Option<&str>,
    ) -> Result<(Action, &Sent), NotHanded> {
        let id = self.word_ask(word).ok_or(NotHanded::Unsent)?;
        let place = self.lies_at(id).ok_or(NotHanded::WithMembers)?;
        let mail = self.inbox(place);
        let sent = mail.ask(id).filter(|_| self.word_waits(word));
        let sent = sent.ok_or(NotHanded::Answered)?;
        let action = sent.action().ok_or(NotHanded::WithMembers)?;
        let worker = self.worker_of(&action);
        if !mail.waits(id) {
            return Err(NotHanded::Read {
                by: worker.map(str::to_owned),
            });
        }
        match worker.filter(|worker| lead == Some(*worker)) {
            Some(lead) => Err(NotHanded::Leads(lead.to_owned())),
            None => Ok((action, sent)),
        }
    }

    /// The one ask of `word` where the word itself lies now: the newest that it sent, since one that moves keeps the word as its
    /// sender. An ask by which a member handed it on is that member's own. None for a word that asks nobody.
    pub fn word_ask(&self, word: WordId) -> Option<MessageId> {
        self.asks_of(&word.to_string()).last()
    }

    /// The asks that `word` sent, in the order logged.
    fn asks_of(&self, word: &str) -> impl Iterator<Item = MessageId> {
        let sent = self.index.traffic.sent(word);
        sent.filter(|id| self.asks_answer(*id))
    }

    /// Whether `word` asks for an answer and the owner has none yet, whatever members answered each other.
    pub(crate) fn word_waits(&self, word: WordId) -> bool {
        self.word_ask(word).is_some()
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
        if self.asks_of(&key).any(|id| traffic.received(member, id)) {
            return Ok(None);
        }
        let asked = match self.line(ask) {
            Some(line) => line.message()?.to,
            None => Vec::new(),
        };
        let instead = asked.into_iter().find(|one| !stands_in(one));
        Ok(instead.map(Instead::Asked))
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
        let is_left = |id: &MessageId| {
            let ends = resolved == Some(*id);
            self.holders(*id)
                .any(|address| !ends || self.reader(address) != Some(member))
        };
        self.asks_of(&word)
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
