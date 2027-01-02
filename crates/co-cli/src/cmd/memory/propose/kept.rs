//! What no note may hold: a text of a task whose texts stay with its members.

use co_core::{
    ClosedTasks,
    Refusal,
    daemon::{
        Daemon,
        ask,
    },
};
use co_ledger::{
    decisions::Ledger,
    notes::{
        Event,
        Form,
        Source,
        Without,
    },
};
use co_messages::{
    envelope::{
        Envelope,
        MessageId,
        ShowRoute,
    },
    messages::room::Room,
};

use crate::cmd::msg::ANSWER;

/// Why a note is turned away. It names neither the task nor its words.
pub(crate) const KEPT: &str = "a note is for every member, and its source, its words or the work it comes from is of a task \
                               whose texts stay with its members (`closed` in build/notes.toml)";

/// A message that a note rests on.
pub(crate) struct Letter {
    /// What it says.
    pub(crate) text: String,
    /// What its sender addressed, and each piece of work that it was sent from, is about, asks for or lay at before, as far as its
    /// opener is told.
    pub(crate) places: Vec<String>,
}

/// Opens the messages that notes rest on.
pub(crate) trait Letters {
    /// The message `id`; refused where it is gone or may not be opened here.
    fn letter(&self, id: MessageId) -> Result<Letter, Refusal>;
}

/// Opens those that the caller of a command sent or got.
pub(crate) struct OwnLetters<'d>(pub(crate) &'d dyn Daemon);

impl Letters for OwnLetters<'_> {
    fn letter(&self, id: MessageId) -> Result<Letter, Refusal> {
        let read = ask::<ShowRoute>(self.0, &id, ANSWER).map_err(|error| {
            Refusal::new(format!(
                "{error}. Who sent or got it can have the note read"
            ))
        })?;
        let Envelope { address, acts, .. } = read.message.envelope;
        let asks = acts.iter().map(|act| act.on().to_string());
        let places = [address].into_iter().chain(asks).chain(read.moved_from);
        Ok(Letter {
            text: read.message.text,
            places: places.collect(),
        })
    }
}

impl Letters for Room {
    /// Any message: only the daemon has the room.
    fn letter(&self, id: MessageId) -> Result<Letter, Refusal> {
        let sent = self.message(id)?;
        let sent = sent.ok_or_else(|| Refusal::new("it is not in the log"))?;
        let about = sent.about.as_ref().map(ToString::to_string);
        let from = sent.from.as_ref().map(ToString::to_string);
        let asks = sent.acts.iter().map(|act| act.on().to_string());
        let places = [sent.address].into_iter().chain(about).chain(from);
        let places = places.chain(asks).chain(sent.moved_from);
        Ok(Letter {
            text: sent.text,
            places: places.chain(sent.to).collect(),
        })
    }
}

/// The closed tasks, and where what belongs to one is looked up.
pub(crate) struct KeptTexts<'k> {
    /// The tasks.
    pub(crate) closed: &'k ClosedTasks,
    /// Every decision of the owner's.
    pub(crate) decisions: &'k Ledger,
    /// The company's messages.
    pub(crate) letters: &'k dyn Letters,
}

impl KeptTexts<'_> {
    /// Whether one of `named`, texts or the names of tasks and pieces, is of a closed task.
    pub(crate) fn any<'w>(&self, named: impl IntoIterator<Item = &'w str>) -> bool {
        named
            .into_iter()
            .any(|text| self.closed.named(text).is_some())
    }

    /// Whether `form` or the `event` beside it names a closed task, or `form` rests on a decision or a message of one. A message
    /// that the caller is not shown leaves that open, which is refused.
    pub(crate) fn holds(
        &self,
        form: &Form,
        event: Option<&Event>,
    ) -> Result<bool, Refusal> {
        let said = match &form.without {
            Without::Said { id } => Some(*id),
            _ => None,
        };
        let source = match &form.source {
            Source::Decision { id } => Some(*id),
            _ => None,
        };
        let decisions = said.into_iter().chain(source);
        let mut decisions = decisions.filter_map(|id| self.decisions.recorded(id));
        if self.any(form.names().iter().map(String::as_str))
            || self.any(event.map(Event::texts).unwrap_or_default())
            || decisions.any(|decision| decision.kept_by(self.closed).is_some())
        {
            return Ok(true);
        }
        let Source::Message { id, .. } = &form.source else {
            return Ok(false);
        };
        let Ok(named) = id.parse() else {
            return Ok(false);
        };
        let letter = self.letters.letter(named).map_err(|error| {
            Refusal::new(format!(
                "{id} could not be read, so whether it may be shown is not known yet: {error}"
            ))
        })?;
        let named = letter.places.iter().chain([&letter.text]);
        Ok(self.any(named.map(String::as_str)))
    }
}
