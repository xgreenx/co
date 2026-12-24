//! The owner's answers to the tasks' questions, put on record in the ledger as the decisions they are.

use std::sync::Arc;

use co_core::{At, Clock as _};
use co_core::{Build, Config, DecisionId, Plan, Refusal, SystemClock, WATCHER};
use co_github::Carry;
use co_ledger::decisions::{Draft, Ends, LOG, Ledger, Level, Reach, Spoken};
use co_messages::msg::question::{Decides, OwnersAnswer};
use co_messages::question::About;
use co_review::company::Company;
use co_review::holds::Untold;
use co_store::roster::Session;
use co_store::store::{Store, Write};
use co_store::task::{TaskFile, Tasks as _};

/// The ledger of the daemon's store.
pub struct LedgerDecides {
    /// The store.
    pub store: Arc<Store>,
    /// The build's tables: the credential patterns a decision is checked for.
    pub config: Config,
    /// The build.
    pub build: Build,
}

impl LedgerDecides {
    /// The reach of an answer to a question about `about`: its row, or the whole task where it names none or its row
    /// left the plan. It ends with the task at the latest.
    fn reach(about: &About, write: &Write<'_>) -> Result<Reach, Refusal> {
        let unread = |e: &dyn ToString| Refusal::new(e.to_string());
        let plan = write
            .text(about.task.as_str(), TaskFile::Plan)
            .map_err(|e| unread(&e))?;
        let plan = Plan::from(plan.as_str());
        let named = about
            .row
            .iter()
            .filter(|name| plan.rows().iter().any(|row| name.names(row)));
        let level = Level::Task {
            task: about.task.clone(),
            rows: named.cloned().collect(),
        };
        Reach::of(level, Ends::Task).map_err(|e| unread(&e))
    }
}

impl Decides for LedgerDecides {
    fn decide(&self, answer: &OwnersAnswer<'_>) -> Result<DecisionId, Refusal> {
        let OwnersAnswer {
            about,
            settles,
            replaces,
            said,
        } = *answer;
        let words = said.quote().map_err(|e| Refusal::new(e.to_string()))?;
        let refused = |e: &dyn ToString| Refusal::new(e.to_string());
        self.store.write(|write| {
            let log = write.read_log(LOG.folder).map_err(|e| refused(&e))?;
            let ledger: Ledger = log.parse().map_err(|e| refused(&e))?;
            if let Some(recorded) = ledger.on_word(said.id) {
                return Ok(recorded);
            }
            let draft = Draft {
                said: said.at.into(),
                words: words.to_owned(),
                settles: settles.to_owned(),
                task: Some(about.task.to_string()),
                source: said.id.into(),
                // One that was replaced since then is replaced already; the answer stands all the same.
                supersedes: replaces.filter(|older| ledger.stands(*older)),
                reach: Some(Self::reach(about, write)?),
                word: Some(Spoken {
                    id: said.id,
                    sentence: said.sentence.clone(),
                    way: said.way,
                }),
                keeps: None,
            };
            let checked = draft.checked(&self.config.approvals, &*write)?;
            let now: At = SystemClock.now().into();
            let (decision, line) = ledger.add(checked, now)?;
            write
                .add_lines(LOG.folder, &[line], "decision")
                .map_err(|e| refused(&e))?;
            let company = Company {
                config: &self.config,
                build: &self.build,
                store: &self.store,
                session: Session {
                    id: WATCHER.to_owned(),
                    claude: None,
                },
                carry: Box::new(None::<Carry<'_>>),
                holds: Box::new(Untold),
                questions: Box::new(Untold),
            };
            // The decision stands; its page is printed again with the task's next change.
            if let Err(error) = company.print_decisions(write, about.task.as_str()) {
                tracing::warn!(%error, task = %about.task, "the page of a task's decisions stays as it was");
            }
            Ok(decision.id)
        })
    }
}
