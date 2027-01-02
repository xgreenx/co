//! Which of the owner's decisions a model is to judge: each once it is done, on whether somebody can use it again.

use co_core::{
    Build,
    ClosedTasks,
    DecisionId,
};
use co_ledger::decisions::{
    Decision,
    Ledger,
    Moment,
};
use co_reader::ReaderToml;
use co_store::{
    settings::Settings,
    stamp::UtcDay as _,
    store::ReadStore,
};
use jiff::Timestamp;

use crate::{
    duty::PassError,
    unjudged::Reading,
};

/// Has a model judge a decision.
pub trait JudgesDecisions: Send + Sync {
    /// Judges the decision `id` at `now`, and writes down what it is with the note of a yes.
    fn judge(&self, id: DecisionId, now: Timestamp) -> Reading;
}

/// Finds the decisions to judge.
pub(crate) struct ToJudge<'j> {
    /// The decisions, and the tasks that end them.
    pub(crate) store: &'j ReadStore,
    /// Since when decisions are judged, and the closed tasks.
    pub(crate) build: &'j Build,
    /// What no text may hold.
    pub(crate) settings: &'j Settings,
}

impl ToJudge<'_> {
    /// The decisions to judge at `now`, the oldest first: recorded since `[decided]` of `reader.toml` says, done, and not judged as
    /// they read now. None without that table.
    pub(crate) fn at(&self, now: Timestamp) -> Result<Vec<DecisionId>, PassError> {
        let from = match ReaderToml::if_there(self.build) {
            Ok(reader) => reader.and_then(|reader| reader.decided).map(|on| on.from),
            // The notes' reader says so to a team lead.
            Err(error) => {
                tracing::warn!(%error, "no decision is judged");
                None
            }
        };
        let Some(from) = from else {
            return Ok(Vec::new());
        };
        let ledger = Ledger::of(self.store)?;
        let moment = Moment::at(self.store, now.utc_day());
        let closed = self.build.closed_tasks()?;
        let new = ledger
            .current()
            .filter(|decision| Timestamp::from(decision.at) >= from);
        Ok(new
            .filter(|decision| ledger.to_judge(decision, &moment).is_some())
            .filter(|decision| !self.keeps(decision, &closed))
            .map(|decision| decision.id)
            .collect())
    }

    /// Whether no model is shown `decision`: it is of a task of `closed`, a text of it names one, or one holds a credential.
    fn keeps(&self, decision: &Decision, closed: &ClosedTasks) -> bool {
        let question = decision.question.as_ref();
        let asked_for = question.and_then(|question| question.task.as_ref());
        let texts = [
            Some(decision.words.as_str()),
            Some(decision.settles.as_str()),
            decision.task.as_deref(),
            question.map(|question| question.text.as_str()),
            asked_for.map(|task| task.as_str()),
        ];
        let approvals = &self.settings.now().config.approvals;
        decision.kept_by(closed).is_some()
            || texts.into_iter().flatten().any(|text| {
                closed.named(text).is_some() || approvals.note_secret(text).is_some()
            })
    }
}
