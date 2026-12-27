//! A task's open pull requests.

use co_core::{
    At,
    MemberName,
    Repo,
};
use co_github::Size;
use co_store::task::{
    NoCarry,
    Task,
    Who,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    link::{
        PrLink,
        SizedPr,
        Sizes,
    },
    reader::Reader,
};

/// A pull request a task links that is neither merged nor closed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenPr {
    /// The account its repository belongs to.
    pub owner: String,
    /// Its repository, without the account.
    pub repo: String,
    /// Its number.
    pub number: u64,
    /// How much it changes; none where GitHub has not told it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Size>,
    /// The member that linked it, who need not be its author.
    pub registered_by: Option<MemberName>,
    /// Whose move it is.
    #[serde(rename = "move")]
    pub next: Next,
    /// Always none: a time that moves with each event of the request would send the task's whole entry in `page.stream`
    /// again. The field stays while a page's samples hold it, since `co` serves no page that reads what it doesn't answer.
    pub since: Option<At>,
    /// The plan rows it is for, by their ids, in the order named.
    pub rows: Vec<String>,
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
    /// The open pull requests of `task`, in the order linked, each with what `sizes` knows of it.
    pub(crate) fn prs(
        &self,
        task: &Task,
        repos: &[Repo],
        sizes: &dyn Sizes,
    ) -> Vec<OpenPr> {
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry);
        let mut open = Vec::new();
        for (name, session) in &task.prs {
            let Some(pr) = name.pull_request() else {
                continue;
            };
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
            if self
                .screen
                .names([task.id.as_str(), &url].into_iter().chain(by), repos)
            {
                continue;
            }
            let SizedPr {
                pr:
                    PrLink {
                        owner,
                        repo,
                        number,
                    },
                size,
            } = SizedPr::of(pr.clone(), sizes);
            let rows = task.rows_of(pr).iter();
            let rows = rows.filter(|row| !self.screen.names([row.as_str()], repos));
            open.push(OpenPr {
                owner,
                repo,
                number,
                size,
                registered_by,
                next,
                since: None,
                rows: rows.cloned().collect(),
            });
        }
        open
    }
}
