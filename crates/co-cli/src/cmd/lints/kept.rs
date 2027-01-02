//! What the checks that a repository keeps say of a pull request, and the process in which they run.

use std::{
    env,
    io::{
        self,
        Write as _,
    },
    process::ExitCode,
    sync::Arc,
};

use clap::Args;
use co_core::{
    Refusal,
    daemon::ask,
};
use co_github::github::pull_request::PullRequest;
use co_lints::{
    Gap,
    Kept,
    KeptRules,
    Origin,
};
use co_watch::lints::{
    KeptHanded,
    KeptProgram,
    KeptRoute,
    KeptRuns,
    LintAsk,
};

use super::JUDGED;
use crate::Company;

impl Company<'_> {
    /// The checks that each repository keeps.
    pub(crate) fn kept_rules(&self) -> Result<KeptRules, Refusal> {
        KeptRules::of(self.build()).map_err(Refusal::of)
    }

    /// What the kept checks of its repository say of `pr`; none where it keeps none, or where the base of `pr` was not read.
    pub(crate) fn kept(&self, pr: &PullRequest) -> Result<Option<Kept>, Refusal> {
        let asked = LintAsk::of(pr).map(|change| self.kept_at(&change));
        Ok(asked.transpose()?.flatten())
    }

    /// What they say of `change`. A daemon that does not tell, an older one among them, had none of them look yet.
    pub(crate) fn kept_at(&self, change: &LintAsk) -> Result<Option<Kept>, Refusal> {
        let rules = self.kept_rules()?;
        let of = rules.of_repo(&change.repo);
        let Some(of) = of.filter(|of| !of.checks.is_empty()) else {
            return Ok(None);
        };
        let asked = self
            .daemon()
            .and_then(|daemon| Ok(ask::<KeptRoute>(daemon, change, JUDGED)?));
        Ok(Some(asked.unwrap_or_else(|why| {
            let gap =
                Gap::NotYet(format!("the daemon does not tell what they say: {why}"));
            Kept::none_of(of, Origin::NotKnown, &gap)
        })))
    }

    /// What they say of `pr` for its reader to post, where it is not known to be ours; none where there is nothing.
    pub(super) fn kept_outside(
        &self,
        pr: &PullRequest,
    ) -> Result<Option<String>, Refusal> {
        let kept = self.kept(pr)?;
        let kept =
            kept.filter(|kept| !kept.origin.is_ours() || !pr.author.opened_by_us());
        Ok(kept.and_then(|kept| kept.to_post()))
    }
}

/// `co kept-checks`: what the daemon starts to have the checks that a repository keeps run on a change.
#[derive(Debug, Args)]
pub struct KeptChecksArgs {}

impl KeptChecksArgs {
    /// The command below `co`.
    const NAME: &'static str = "kept-checks";

    /// Runs of this binary's `co kept-checks`.
    pub(crate) fn runs() -> io::Result<KeptRuns> {
        let words = vec![
            env::current_exe()?.display().to_string(),
            Self::NAME.to_owned(),
        ];
        Ok(KeptRuns::by(Arc::new(KeptProgram(words)), KeptRuns::TIME))
    }

    /// Answers as a process; 1 with `co: <why>` where it can't.
    pub(crate) fn alone(&self) -> ExitCode {
        match KeptHanded::answer(io::stdin().lock(), io::stdout()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                // Standard error may be closed; the exit code still tells.
                writeln!(io::stderr(), "co: co {}: {why}", Self::NAME).ok();
                ExitCode::FAILURE
            }
        }
    }
}
