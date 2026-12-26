//! Where a plan row stands, worked out at each look from what people and `co`'s own commands wrote.

use std::fmt;

use co_core::PullRequestRef;

use super::{
    OwnerCell,
    Row,
    Wait,
};

/// Where a plan row stands now: the first of these that fits it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowState<'r> {
    /// It ended with its work in.
    Done,
    /// It ended with nobody doing it.
    Dropped,
    /// A person holds it, as its state cell says.
    Held(String),
    /// Nobody can start it until what it names has come.
    Waits {
        /// Why.
        wait: Wait,
        /// The member who took it, who lets it go.
        by: Option<&'r str>,
    },
    /// The member who took it has requests linked to it open.
    InReview {
        /// The member, who answers their reviewers.
        by: &'r str,
        /// The open requests.
        prs: Vec<&'r PullRequestRef>,
    },
    /// This member took it.
    Taken(&'r str),
    /// Whoever its owner cell names may begin it, and goes on in any request of it still open; none where the cell
    /// names nobody in any form.
    Ready(Option<OwnerCell<'r>>),
}

impl<'r> RowState<'r> {
    /// How `row` stands, where it waits as `wait` says and these requests linked to it are open.
    pub(crate) fn of(
        row: &'r Row,
        wait: Option<Wait>,
        prs: Vec<&'r PullRequestRef>,
    ) -> RowState<'r> {
        if let Some(ended) = RowState::ended(row) {
            return ended;
        }
        if let Some(why) = row.on_hold() {
            return RowState::Held(Row::cut(why));
        }
        let by = row.taker();
        if let Some(wait) = wait {
            return RowState::Waits { wait, by };
        }
        match (by, prs.is_empty()) {
            (Some(by), false) => RowState::InReview { by, prs },
            (Some(by), true) => RowState::Taken(by),
            (None, _) => RowState::Ready(row.cell()),
        }
    }

    /// Whether whoever its owner cell names can begin it now.
    pub fn ready(&self) -> bool {
        matches!(self, RowState::Ready(_))
    }

    /// How `row` ended, by its own cells alone; none where it has not.
    pub fn ended(row: &Row) -> Option<RowState<'static>> {
        // Behind `done` the plan often writes how it went, which leaves nothing to do.
        if row.done() || row.half_done() {
            return Some(RowState::Done);
        }
        (row.closed() || row.half_closed()).then_some(RowState::Dropped)
    }

    /// Why nobody can start the row now: it is held or waits. None where it can be begun or has been.
    pub fn wait(&self) -> Option<Wait> {
        match self {
            RowState::Held(why) => Some(Wait::State(why.clone())),
            RowState::Waits { wait, .. } => Some(wait.clone()),
            RowState::Done
            | RowState::Dropped
            | RowState::InReview { .. }
            | RowState::Taken(_)
            | RowState::Ready(_) => None,
        }
    }
}

impl fmt::Display for RowState<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RowState::Done => f.write_str("is done"),
            RowState::Dropped => f.write_str("is dropped"),
            RowState::Held(why) => write!(f, "is {why}"),
            RowState::Waits { wait, .. } => write!(f, "{wait}"),
            RowState::InReview { prs, .. } => {
                let prs: Vec<String> = prs.iter().map(ToString::to_string).collect();
                write!(f, "is in review in {}", prs.join(", "))
            }
            RowState::Taken(by) => write!(f, "is taken by {by}"),
            RowState::Ready(Some(who)) => write!(f, "is ready for {who}"),
            RowState::Ready(None) => {
                f.write_str("is ready for nobody its owner cell names")
            }
        }
    }
}
