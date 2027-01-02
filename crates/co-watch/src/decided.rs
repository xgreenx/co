//! Which of the owner's decisions a model is to judge: each once it is done, on whether somebody can use it again.

use co_core::{
    Build,
    DecisionId,
};
use co_ledger::decisions::{
    Decision,
    Ledger,
    Moment,
    Reader,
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
    /// The decisions to judge at `now`, the oldest first: recorded since `[decided]` of `reader.toml` says, done with each feature
    /// they ask for built or given up, and not judged as they read now. None without that table.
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
        let anybody = Reader::anybody(self.build.closed_tasks()?);
        let new = ledger
            .current()
            .filter(|decision| Timestamp::from(decision.at) >= from);
        Ok(ledger
            .to_judge(new, &moment)?
            .into_iter()
            .map(|due| due.decision)
            .filter(|decision| !self.keeps(&ledger, decision, &anybody))
            .map(|decision| decision.id)
            .collect())
    }

    /// Whether no model is shown `decision` of `ledger`: it is of a closed task, or what `anybody` may read of it names one or holds
    /// a credential, or nobody may read what the owner was asked.
    fn keeps(&self, ledger: &Ledger, decision: &Decision, anybody: &Reader<'_>) -> bool {
        let Ok(question) = anybody.question(decision).transpose() else {
            return true;
        };
        let words = ledger.words(decision, anybody);
        let of = [decision.task.as_deref(), decision.reaches_only()];
        let texts = [Some(&*words), Some(&*decision.settles), question.as_deref()];
        let approvals = &self.settings.now().config.approvals;
        texts.into_iter().chain(of).flatten().any(|text| {
            anybody.reads(text, &[]).is_err() || approvals.note_secret(text).is_some()
        })
    }
}
