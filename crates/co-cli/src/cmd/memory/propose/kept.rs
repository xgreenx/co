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
        Form,
        Source,
        Without,
    },
};
use co_messages::envelope::ShowRoute;

use crate::cmd::msg::ANSWER;

/// Why a note is turned away. It names neither the task nor its words.
pub(crate) const KEPT: &str = "a note is for every member, and its source, its words or the work it comes from is of a task \
                               whose texts stay with its members (`closed` in build/notes.toml)";

/// The closed tasks, and where what belongs to one is looked up.
pub(crate) struct KeptTexts<'k> {
    /// The tasks.
    pub(crate) closed: &'k ClosedTasks,
    /// Every decision of the owner's.
    pub(crate) decisions: &'k Ledger,
    /// The company's messages.
    pub(crate) daemon: &'k dyn Daemon,
}

impl KeptTexts<'_> {
    /// Refuses a note out of `work`, by the names of its tasks and pieces, where one is closed.
    pub(crate) fn admit_work<'w>(
        &self,
        work: impl IntoIterator<Item = &'w str>,
    ) -> Result<(), Refusal> {
        match work
            .into_iter()
            .any(|named| self.closed.named(named).is_some())
        {
            true => Err(Refusal::new(KEPT)),
            false => Ok(()),
        }
    }

    /// Refuses `form` where it names a closed task, or rests on a decision or a message of one.
    pub(crate) fn admit(&self, form: &Form) -> Result<(), Refusal> {
        let names = form.names();
        self.admit_work(names.iter().map(String::as_str))?;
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
        if decisions.any(|decision| decision.kept_by(self.closed).is_some()) {
            return Err(Refusal::new(KEPT));
        }
        let Source::Message { id, .. } = &form.source else {
            return Ok(());
        };
        let message = id.parse().ok();
        // One that is gone shows nobody anything.
        let message =
            message.and_then(|id| ask::<ShowRoute>(self.daemon, &id, ANSWER).ok());
        match message {
            Some(read) => self.admit_work([
                read.message.text.as_str(),
                read.message.envelope.address.as_str(),
            ]),
            None => Ok(()),
        }
    }
}
