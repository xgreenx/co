//! The seats of a request that is to merge by a decision of the owner which does not name it: an architect and a
//! security auditor each say whether its words cover the change.

use co_core::{
    At,
    Changed,
    Config,
    Decision,
    DecisionId,
    PullRequestRef,
    Refusal,
    Ruling,
    company::OWNER,
};
use co_github::{
    GitHub,
    GitHubError,
};
use co_store::task::{
    Cast,
    Lacks,
    Said,
    Task,
    Uncovered,
    WordAsked,
};

use super::{
    Calls,
    Live,
    Open,
};
use crate::unbegun::Attendance;

/// Who knows what a decision of the owner says of a request.
pub trait KnowsYes: Send + Sync {
    /// Whether `id` holds for the merge of `pr` and does not link it, so that others say whether its words cover it.
    fn asks_covers(&self, pr: &PullRequestRef, id: DecisionId) -> Result<bool, Refusal>;
}

/// The decision of the owner by which a request is to merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    id: DecisionId,
    /// When the request named it.
    at: At,
    /// Whether a task that links the request asks the owner about each of its merges.
    asking: bool,
}

/// What a seat is asked of the decision by which its request is to merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cover {
    id: DecisionId,
    /// Whether one of its role approved the same commit already.
    pub(crate) approved: bool,
}

impl Named {
    /// The one that `pr` of `task` names, `asking` where a task asks the owner about its merge.
    pub(crate) fn of(task: &Task, pr: &PullRequestRef, asking: bool) -> Option<Named> {
        let (id, at) = task.request(pr)?.decided()?;
        Some(Named { id, at, asking })
    }

    /// Whether one of `lacks`' role read the commit after the request named it, and said that its words do not cover the
    /// change.
    fn answered(&self, lacks: &Uncovered) -> bool {
        lacks.said.iter().any(|said| {
            said.at >= self.at && matches!(&said.why, Lacks::Names(ids) if ids.is_empty())
        })
    }
}

impl Cover {
    /// What the ask for the seat says of the decision.
    pub(crate) fn asks(&self) -> String {
        format!("\n- **By {OWNER}'s word:** {}", WordAsked(self.id))
    }
}

impl<G: GitHub + Send + Sync + 'static, A: Attendance> Calls<G, A> {
    /// Leaves `one` the decision it names only where others say whether the words cover it. Where that does not read, it
    /// stays as it was.
    pub(crate) fn weigh(&self, one: &mut Open) {
        let (Some(named), Some(pr)) = (one.named, one.change.pull_request()) else {
            return;
        };
        let asks = self.yes.asks_covers(pr, named.id).unwrap_or_else(|error| {
            tracing::warn!(%error, %pr, "co_watch::calls: what the owner decided did not read");
            let known = self.looked.vacant.get(&one.change);
            known.is_some_and(|known| known.named.is_some())
        });
        if !asks {
            one.named = None;
        }
    }

    /// The roles that have yet to say at `live`'s commit whether the decision that `open` of `task` names covers it, by
    /// the last verdict of each role there, `cast`, and the checks that count, `said`.
    pub(crate) fn covers(
        &self,
        config: &Config,
        (open, live): (&Open, &Live),
        task: &Task,
        (cast, said): (&Cast<'_>, &Said),
    ) -> Result<Vec<(&'static str, Cover)>, GitHubError> {
        let (Some(named), Some(pr)) = (open.named, open.change.pull_request()) else {
            return Ok(Vec::new());
        };
        // Whoever opened one from outside merges it.
        if (open.outside.is_some() && !live.ours)
            || !self.is_owners(config, (pr, live, named), (cast, said))?
        {
            return Ok(Vec::new());
        }
        let own = |member: &str| task.self_reviewer(pr) == Some(member);
        let lacks = task.uncovered(&pr.into(), (&live.sha, named.id), &config.roles, own);
        let open = lacks.into_iter().filter(|lacks| !named.answered(lacks));
        Ok(open
            .map(|lacks| {
                let approved = lacks
                    .said
                    .iter()
                    .any(|said| matches!(said.why, Lacks::Names(_)));
                (
                    lacks.role,
                    Cover {
                        id: named.id,
                        approved,
                    },
                )
            })
            .collect())
    }

    /// Whether the merge of `pr` at `live`'s commit is the owner's, whatever the roles say there that did not approve yet.
    fn is_owners(
        &self,
        config: &Config,
        (pr, live, named): (&PullRequestRef, &Live, Named),
        (cast, said): (&Cast<'_>, &Said),
    ) -> Result<bool, GitHubError> {
        if named.asking {
            return Ok(true);
        }
        let listed = self.looked.files.list(
            &*self.github,
            pr,
            Some(&live.sha),
            self.sends.clock.now(),
        )?;
        let files = listed.files().unwrap_or_default();
        let changed: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        let approved = |role: &str| {
            cast.0
                .iter()
                .any(|one| one.role == *role && one.decision == Decision::Approve)
        };
        let ruling = config
            .approvals
            .merge
            .ruling(&pr.repo, &changed, |role, check| {
                !approved(role) || said.holds(role, check)
            });
        Ok(ruling != Ruling::Company)
    }
}
