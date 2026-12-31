//! The lints whose finds the authors explain more often than they mend: a team lead hears of each once.

use std::{
    collections::BTreeSet,
    sync::Arc,
    time::Duration,
};

use co_core::TEAM_LEAD;
use co_messages::messages::record::Wake;
use co_review::{
    answers::{
        CountsLints as _,
        LintCount,
        LintCounts,
    },
    company::CompanyError,
};
use co_store::store::ReadStore;
use co_watch::duty::{
    Duty,
    Tell,
};
use jiff::Timestamp;

/// The duty over the answers about what the lints found.
pub struct IdleLints {
    /// The tasks with their answers.
    pub store: Arc<ReadStore>,
}

impl Duty for IdleLints {
    const NAME: &'static str = "idle-lints";
    const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    /// The lints a team lead heard of. One that is mended more often again is told anew the next time.
    type Told = BTreeSet<String>;
    type Error = CompanyError;

    fn pass(
        &mut self,
        told: &mut BTreeSet<String>,
        now: Timestamp,
    ) -> Result<Vec<Tell>, CompanyError> {
        let LintCounts(counts) = self.store.lint_counts(now)?;
        let idle = counts.into_iter().filter(|(_, count)| count.is_idle());
        let idle: Vec<(String, LintCount)> = idle.collect();
        let new = idle.iter().filter(|(lint, _)| !told.contains(lint));
        let tells = new.map(|(lint, LintCount { mended, why_not, .. })| {
            let text = format!(
                "**The lint `{lint}` asks in vain more often than not:** in thirty days authors mended {mended} of its \
                 finds and said of {why_not} why the code stays. Have it find less, or set its `mode` in `lints.toml` to \
                 `off`. `co costs` shows each lint."
            );
            Tell::notice(TEAM_LEAD, text, Wake::Now)
        });
        let tells = tells.collect();
        *told = idle.into_iter().map(|(lint, _)| lint).collect();
        Ok(tells)
    }
}
