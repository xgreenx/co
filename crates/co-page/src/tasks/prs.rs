//! A task's open pull requests.

use co_core::{At, MemberName, Repo};
use co_ledger::decisions::RowName;
use co_shown::Line;
use co_store::task::{NoCarry, Task, Who};
use serde::{Deserialize, Serialize};

use crate::link::PrLink;
use crate::reader::Reader;

/// A pull request a task links that is neither merged nor closed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenPr {
    /// The account its repository belongs to.
    pub owner: String,
    /// Its repository, without the account.
    pub repo: String,
    /// Its number.
    pub number: u64,
    /// The row of the task's plan it is for; none for one of no row, and where the page never shows the row.
    pub row: Option<Line>,
    /// The member that linked it, who need not be its author.
    pub registered_by: Option<MemberName>,
    /// Whose move it is.
    #[serde(rename = "move")]
    pub next: Next,
    /// Since when.
    pub since: At,
}

/// Who acts next on an open pull request, as the task's log tells: an approval that a merge of the base carries over
/// is not counted, as only GitHub knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Next {
    /// Its author.
    Author,
    /// Its reviewers.
    Reviewers,
    /// Whoever merges it.
    Merge,
}

impl Next {
    /// Who `who` names; none for a pull request that is merged or closed.
    fn of(who: &Who) -> Option<Next> {
        match who {
            Who::Author => Some(Next::Author),
            Who::Reviewers => Some(Next::Reviewers),
            Who::Merge => Some(Next::Merge),
            Who::Settled(_) => None,
        }
    }
}

impl Reader {
    /// The open pull requests of `task`, in the order linked, each beside the row its log names, which only the plan can
    /// judge: `row` is none in each.
    pub(crate) fn prs(&self, task: &Task, repos: &[Repo]) -> Vec<(OpenPr, Option<RowName>)> {
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry);
        let mut open = Vec::new();
        for (pr, session) in &task.prs {
            let Ok(turn) = turns.turn(pr);
            let Some(turn) = turn else {
                continue;
            };
            let Some(next) = Next::of(&turn.who) else {
                continue;
            };
            let registered_by = self.member(session);
            let by = registered_by.as_ref().map(MemberName::as_str);
            let url = pr.to_string();
            if self.screen.names([task.id.as_str(), &url].into_iter().chain(by), repos) {
                continue;
            }
            let PrLink { owner, repo, number } = PrLink::from(pr.clone());
            let open_pr = OpenPr {
                owner,
                repo,
                number,
                row: None,
                registered_by,
                next,
                since: turn.since,
            };
            open.push((open_pr, task.pr_rows.get(pr).and_then(|row| row.parse().ok())));
        }
        open
    }
}
