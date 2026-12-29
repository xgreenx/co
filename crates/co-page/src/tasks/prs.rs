//! A task's open pull requests.

use co_core::{
    At,
    MemberName,
    Repo,
};
use co_store::{
    Mover,
    Movers,
    task::{
        NoCarry,
        Of,
        Task,
        Who,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    link::PrLink,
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

/// Who acts next on an open pull request: as it was last judged, else as the task's log tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Next {
    /// Its author.
    Author,
    /// Its reviewers, or the team lead, who decides the round of reviews.
    Reviewers,
    /// Whoever merges it, or nobody: it merges by itself, or what keeps it passes.
    Merge,
}

impl Next {
    /// Whose move `judged` says it is, or `who`, the log, where nobody judged the pull request yet; none for one that is
    /// merged or closed.
    pub(crate) fn of(judged: Option<&Mover>, who: &Who) -> Option<Next> {
        Some(match (who, judged) {
            (Who::Settled(_), _) => return None,
            (_, Some(Mover::Author(_))) | (Who::Author, None) => Next::Author,
            (_, Some(Mover::Reviewers(_) | Mover::Lead)) | (Who::Reviewers, None) => {
                Next::Reviewers
            }
            (
                _,
                Some(
                    Mover::Holder
                    | Mover::Merger
                    | Mover::Manager
                    | Mover::Owner
                    | Mover::Nobody(_),
                ),
            )
            | (Who::Merge, None) => Next::Merge,
        })
    }
}

impl Reader {
    /// The open pull requests of `task`, in the order linked, each with whose move it is by `movers`, which read the staff
    /// themselves.
    pub(crate) fn prs(
        &self,
        task: &Task,
        repos: &[Repo],
        movers: &dyn Movers,
    ) -> Vec<OpenPr> {
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry);
        let mut open = Vec::new();
        for (name, session) in &task.prs {
            let Some(pr) = task.shown_by(name) else {
                continue;
            };
            let Ok(turn) = turns.turn(pr);
            let Some(turn) = turn else {
                continue;
            };
            let judged = movers.mover(pr).map(|last| last.mover);
            let Some(next) = Next::of(judged.as_ref(), &turn.who) else {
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
            let PrLink {
                owner,
                repo,
                number,
            } = PrLink::from(pr.clone());
            let rows = task.rows_of(pr, Of::Any).iter();
            let rows = rows.filter(|row| !self.screen.names([row.as_str()], repos));
            open.push(OpenPr {
                owner,
                repo,
                number,
                registered_by,
                next,
                since: None,
                rows: rows.cloned().collect(),
            });
        }
        open
    }
}
