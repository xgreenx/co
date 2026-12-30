//! How far an action is, such as the work on a plan row or a review, as whoever was at it last wrote it.

use std::fmt;

use co_core::{
    ActionSummed,
    Body,
    Refusal,
    Summed,
    TaskId,
};
use co_store::{
    action::{
        Act,
        Action,
        Endings,
        NamedAction,
    },
    order::Subtask,
    store::ReadStore,
    task::{
        Summary,
        Task,
        Tasks,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

/// The newest summary of an action, as a member reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryOf {
    /// The row or the action's key.
    of: String,
    /// The name of the member who wrote it.
    by: String,
    summary: Summary,
}

impl SummaryOf {
    /// That of the row of `task_id` that `named` gives, in `tasks`; refused where nobody wrote one.
    pub fn read(
        tasks: &impl Tasks,
        task_id: &TaskId,
        named: &str,
    ) -> Result<SummaryOf, CompanyError> {
        let words: Vec<&str> = named.split_whitespace().collect();
        let task = tasks.load(task_id.as_str())?;
        let row = Company::one_row(task_id, &*tasks.plan(&task.id)?, &words)?;
        let row = Subtask {
            task: task_id.clone(),
            row: row.id().to_owned(),
        };
        let summary = SummaryOf::of(&task, &row).ok_or_else(|| {
            Refusal::new(format!(
                "nobody wrote a summary of row {} of {task_id}.",
                row.row
            ))
        })?;
        Ok(summary)
    }

    /// That of `row` of `task`; none where nobody wrote one.
    pub fn of(task: &Task, row: &Subtask) -> Option<SummaryOf> {
        let summary = task.summaries.get(&row.row)?;
        Some(SummaryOf::told(task, row.to_string(), summary))
    }

    /// That of `action`, as the log of its task in `store` holds it; none where nobody wrote one.
    pub fn of_action(
        store: &ReadStore,
        action: &Action,
    ) -> Result<Option<SummaryOf>, CompanyError> {
        let Some(task) = action.task(store)? else {
            return Ok(None);
        };
        let summary = task.summary_of(action);
        Ok(summary.map(|summary| SummaryOf::told(&task, action.to_string(), summary)))
    }

    fn told(task: &Task, of: String, summary: &Summary) -> SummaryOf {
        SummaryOf {
            of,
            by: task.names.get(&summary.by).unwrap_or(&summary.by).clone(),
            summary: summary.clone(),
        }
    }
}

impl fmt::Display for SummaryOf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let SummaryOf { of, by, summary } = self;
        write!(f, "{of}, {by} at {}:\n{}", summary.at, summary.text)
    }
}

/// Whether the member with `session` may write how far `action` of `task` is: it was given that last, and wrote nothing of the
/// change that it judges.
pub(crate) fn may_sum_up(
    store: &ReadStore,
    task: &Task,
    session: &str,
    action: &Action,
) -> Result<bool, CompanyError> {
    let roster = store.roster()?;
    let named = NamedAction::Key(action.clone());
    if !Endings::of(store).has_last(&roster, session, &named)? {
        return Ok(false);
    }
    Ok(match &action.act {
        Act::Review { change, .. } | Act::Cover(change) => {
            let own = task.member_id(session);
            !task.writers(change).any(|member| member == own)
        }
        _ => true,
    })
}

impl Company<'_> {
    /// Writes how far this session's member is with the row of `task_id` that `named` gives, in place of what stood there;
    /// refused for a row that another took last, unless the work on it was given to this member's chat since.
    pub fn sum_up(
        &mut self,
        task_id: &TaskId,
        named: &str,
        text: &str,
    ) -> Result<Subtask, CompanyError> {
        let text = Company::worded(text, "say how far the row is.")?;
        self.clean(text)?;
        let words: Vec<&str> = named.split_whitespace().collect();
        let store = self.store;
        let roster = store.reading().roster()?;
        let own = self.session.id.clone();
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let row = Company::one_row(task_id, &*write.plan(&task.id)?, &words)?;
            let of = Subtask {
                task: task_id.clone(),
                row: row.id().to_owned(),
            };
            let named = NamedAction::Row(of.clone());
            let mut endings = Endings::of(store.reading());
            if !endings.has_last(&roster, &own, &named)? {
                self.its_builder(&task, &row)?;
            }
            let summed = Summed {
                row: of.row.clone(),
                text: text.to_owned(),
            };
            self.append(write, task_id.as_str(), summed.into(), None)?;
            Ok(of)
        })
    }

    /// Writes how far this session's member is with `action`, in place of what stood there; refused where the
    /// action was given to another last.
    pub fn sum_up_action(
        &mut self,
        action: &Action,
        text: &str,
    ) -> Result<(), CompanyError> {
        if let Act::Work(row) = &action.act {
            self.sum_up(&row.task, &row.row, text)?;
            return Ok(());
        }
        let text = Company::worded(text, "say how far it is.")?;
        self.clean(text)?;
        let store = self.store;
        let task = action.task(store.reading())?;
        let task = task.ok_or_else(|| {
            Refusal::new(format!(
                "no task holds {action}, so nothing keeps a summary of it."
            ))
        })?;
        if !may_sum_up(store.reading(), &task, &self.session.id, action)? {
            return Err(Refusal::new(format!(
                "{action} was not given to you last, or you wrote a part of it: only its reader says how far it is."
            ))
            .into());
        }
        store.write(|write| {
            let summed: Body = ActionSummed {
                action: action.to_string(),
                text: text.to_owned(),
            }
            .into();
            self.append(write, &task.id, summed, None)?;
            Ok(())
        })
    }
}
