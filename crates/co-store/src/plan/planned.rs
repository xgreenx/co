//! A task's plan as `co` last wrote it, which each other write of the file starts from.

use co_core::{
    Refusal,
    TEAM_LEAD,
};

use super::Plan;
use crate::{
    called::called,
    store::{
        ReadStore,
        StoreError,
    },
};

/// So many rows a refusal names at most.
const NAMED: usize = 5;

/// A task's `plan.md` as `co plan` last wrote it, or as the task began. A take or an unassign writes the whole
/// file as co's plan, and the push gate's authors come from it, so either writes only while the file reads exactly so.
pub struct LastPlanned<'a> {
    /// The task.
    task_id: &'a str,
    /// The text `co plan` last wrote, or else the template that the task began with; empty where there was none.
    text: String,
}

impl<'a> LastPlanned<'a> {
    /// The plan of `task_id` as `store`'s last commit holds it from `co plan`.
    pub fn of(
        store: &ReadStore,
        task_id: &'a str,
    ) -> Result<LastPlanned<'a>, StoreError> {
        Ok(LastPlanned {
            task_id,
            text: store.snapshot()?.planned(task_id)?,
        })
    }

    /// Whether `held` is the text that was written.
    pub fn is(&self, held: &str) -> bool {
        held == self.text
    }

    /// Why a write over `held` is refused: rows, or else the header, read otherwise than `co plan` last wrote them.
    pub fn refusal(&self, held: &str) -> Option<Refusal> {
        if self.is(held) {
            return None;
        }
        let changed = Plan::from(held).differing(&Plan::from(self.text.as_str()));
        let more = match changed.len().saturating_sub(NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        Some(Refusal::new(match changed.is_empty() {
            false => format!(
                "rows {}{more} of {}'s plan.md read otherwise than `co plan` last wrote them: ask the {:#} to write \
                 them with co plan.",
                changed[..changed.len().min(NAMED)].join(", "),
                self.task_id,
                called(TEAM_LEAD)
            ),
            true => format!(
                "the text of {}'s plan.md reads otherwise than `co plan` last wrote it: ask the {:#} to write it \
                 with co plan.",
                self.task_id,
                called(TEAM_LEAD)
            ),
        }))
    }
}
