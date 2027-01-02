//! The owner's answers to the tasks' questions, put on record in the ledger as the decisions they are.

use std::sync::Arc;

use co_core::{
    At,
    Build,
    Clock as _,
    DecisionId,
    Refusal,
    SystemClock,
    WATCHER,
    company::OWNER,
};
use co_ledger::{
    Signature,
    decisions::{
        Cuts as _,
        Draft,
        Ends,
        Ledger,
        Level,
        OwnerAsked,
        Reach,
        Spoken,
        Wanted,
    },
    notes::Notes,
};
use co_messages::{
    msg::question::{
        Decides,
        OwnersAnswer,
    },
    question::About,
};
use co_review::company::Company;
use co_store::{
    settings::Settings,
    store::{
        Store,
        Write,
    },
    task::Tasks as _,
};

/// The ledger of the daemon's store.
pub struct LedgerDecides {
    /// The store.
    pub store: Arc<Store>,
    /// The build's tables: the credential patterns a decision is checked for.
    pub settings: Settings,
    /// The build.
    pub build: Build,
}

impl LedgerDecides {
    /// The reach of an answer to a question about `about`: its row, or the whole task where it names none or its row
    /// left the plan. It ends with the task at the latest.
    fn reach(about: &About, write: &Write<'_>) -> Result<Reach, Refusal> {
        let plan = write.plan(about.task.as_str())?;
        let named = about
            .row
            .iter()
            .filter(|name| plan.every().iter().any(|row| name.names(row)));
        let level = Level::Task {
            task: about.task.clone(),
            rows: named.cloned().collect(),
        };
        Reach::of(level, Ends::Task).map_err(Refusal::from)
    }
}

impl Decides for LedgerDecides {
    fn decide(&self, answer: &OwnersAnswer<'_>) -> Result<DecisionId, Refusal> {
        let OwnersAnswer {
            about,
            settles,
            put,
            replaces,
            chosen,
            difference,
            said,
        } = *answer;
        let words = said.quote()?;
        self.store.write(|write| {
            let ledger = Ledger::of(write)?;
            if let Some(recorded) = ledger.on_word(said.id) {
                return Ok(recorded);
            }
            let set = self.settings.now();
            let approvals = &set.config.approvals;
            let closed = self.build.closed_tasks().map_err(Refusal::of)?;
            let difference = difference.and_then(|id| ledger.difference(id));
            let kept = |text: &str| {
                difference.map_or_else(Vec::new, |one| {
                    ledger.kept_about(one, text, &*write, closed.clone())
                })
            };
            let question = put.map(|put| {
                let text = approvals.cut(&put.text);
                OwnerAsked {
                    item: Some(put.n),
                    task: put.task.clone(),
                    kept: kept(&text),
                    text,
                }
            });
            // In the owner's own words it repeats the question, which stays with the members of a closed task.
            let settles = match difference {
                Some(one) if !chosen && !kept(settles).is_empty() => {
                    format!("{OWNER} answered on {} in words of their own", one.id)
                }
                _ => settles.to_owned(),
            };
            let draft = Draft {
                said: said.at.into(),
                words: words.to_owned(),
                settles,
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
                message: None,
                question,
                keeps: None,
                wanted: Some(Wanted::Unsaid),
                // What was offered is known to the word that asked it.
                owes_word: set.config.routing.asks_word && !chosen,
            };
            let checked = draft.checked(approvals, &*write)?;
            let now: At = SystemClock.now().into();
            let (decision, line) = ledger.add(checked, now)?;
            write.add_rows(&[line], "decision")?;
            if let Some(old) = decision.supersedes {
                let signature = Signature {
                    by: WATCHER,
                    at: now,
                };
                let replaced = (old, decision.id);
                let (lines, _) =
                    Notes::legible(write)?.decision_replaced(replaced, signature, approvals)?;
                write.add_rows(&lines, "notes a decision touches")?;
            }
            let company = Company::watcher(&set.config, &set.build, self.store.as_ref());
            // The decision stands; its page is printed again with the task's next change.
            if let Err(error) = company.print_decisions(write, about.task.as_str()) {
                tracing::warn!(%error, task = %about.task, "the page of a task's decisions stays as it was");
            }
            Ok(decision.id)
        })
    }
}
