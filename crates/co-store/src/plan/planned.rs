//! A task's plan as `co` last wrote it, which each other write of the file starts from.

use std::fmt;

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

/// What of a plan reads otherwise than `co plan` last wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    /// The ids of the rows; none where only the text around them does.
    rows: Vec<String>,
}

impl fmt::Display for Edited {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rows.is_empty() {
            return f.write_str("the text");
        }
        let named = &self.rows[..self.rows.len().min(NAMED)];
        write!(f, "rows {}", named.join(", "))?;
        match self.rows.len() - named.len() {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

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

    /// The text that was written.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// What of `held` reads otherwise than the text that was written; none where nothing does.
    pub fn edited(&self, held: &str) -> Option<Edited> {
        (!self.is(held)).then(|| Edited {
            rows: Plan::from(held).differing(&Plan::from(self.text.as_str())),
        })
    }

    /// What of the edit that left `held` stands in `after` too, which is written over it.
    pub fn taken_over(&self, held: &str, after: &str) -> Option<Edited> {
        let mut edited = self.edited(held)?;
        if edited.rows.is_empty() {
            return (held == after).then_some(edited);
        }
        let kept = self.edited(after)?.rows;
        edited.rows.retain(|row| kept.contains(row));
        (!edited.rows.is_empty()).then_some(edited)
    }

    /// Why a write over `held` is refused: rows, or else the header, read otherwise than `co plan` last wrote them.
    pub fn refusal(&self, held: &str) -> Option<Refusal> {
        let edited = self.edited(held)?;
        Some(Refusal::new(match edited.rows.is_empty() {
            false => format!(
                "{edited} of {}'s plan.md read otherwise than `co plan` last wrote them: ask the {:#} to write \
                 them with co plan.",
                self.task_id,
                called(TEAM_LEAD)
            ),
            true => format!(
                "{edited} of {}'s plan.md reads otherwise than `co plan` last wrote it: ask the {:#} to write it \
                 with co plan.",
                self.task_id,
                called(TEAM_LEAD)
            ),
        }))
    }
}
