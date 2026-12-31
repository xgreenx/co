//! The seats of a request that is to merge by a decision of the owner which does not name it: an architect and a
//! security auditor each say whether its words cover the change.

use co_core::{
    Config,
    DecisionId,
    Group,
    PullRequestRef,
    company::OWNER,
};
use co_github::{
    GitHub,
    GitHubError,
};
use co_store::task::{
    Lacks,
    Said,
    Task,
    WordAsked,
};

use super::{
    Calls,
    Live,
    Open,
};
use crate::{
    attendance::Attendance,
    unsaid::Words,
};

/// The decision of the owner by which a request is to merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    id: DecisionId,
}

/// What a seat is asked of the decision by which its request is to merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cover {
    id: DecisionId,
    /// Whether one of its role approved the same commit already.
    pub(crate) approved: bool,
}

impl Named {
    /// The one that `pr` of `task` names.
    pub(crate) fn of(task: &Task, pr: &PullRequestRef) -> Option<Named> {
        let id = task.request(pr)?.decision()?;
        Some(Named { id })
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
    /// what the approves that count say, `said`.
    pub(crate) fn covers(
        &self,
        config: &Config,
        (open, live): (&Open, &Live),
        task: &Task,
        said: &Said,
    ) -> Result<Vec<(&'static str, Cover)>, GitHubError> {
        let (Some(named), Some(pr)) = (open.named, open.change.pull_request()) else {
            return Ok(Vec::new());
        };
        // Whoever opened one from outside merges it.
        if (open.outside.is_some() && !live.ours)
            || !self.is_owners(config, (pr, open, live), said)?
        {
            return Ok(Vec::new());
        }
        let own = |member: &str| task.self_reviewer(pr) == Some(member);
        let lacks = task.uncovered(&pr.into(), (&live.sha, named.id), &config.roles, own);
        let open = lacks.into_iter().filter(|lacks| !lacks.is_denied());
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

    /// The roles whose check may leave the merge of `open` to the company and that did not approve `live`'s commit yet, by
    /// what the approves that count say, `said`: an approve of an older commit says nothing of this one. The lines that it
    /// changes are read only where the table asks somebody about one of its paths.
    pub(crate) fn silent(
        &self,
        config: &Config,
        (open, live): (&Open, &Live),
        said: &Said,
    ) -> Result<Vec<Group>, GitHubError> {
        let table = &config.approvals.merge;
        let Some(pr) = open.change.pull_request() else {
            return Ok(Vec::new());
        };
        let mut paths = live.files.iter().flatten();
        if (open.outside.is_some() && !live.ours)
            || open.asks_owner
            || !paths.any(|path| table.is_asked(&pr.repo, path))
        {
            return Ok(Vec::new());
        }
        let now = self.sends.clock.now();
        let sha = Some(&live.sha);
        let listed = self.looked.files.list(&*self.github, pr, sha, now)?;
        let words = Words {
            yes: &*self.yes,
            config,
        };
        let mut silent = words.awaited(pr, listed.files(), said)?;
        silent.retain(|group| group.iter().all(|role| config.roles.has(role)));
        Ok(silent)
    }

    /// Whether the merge of `pr` at `live`'s commit is the owner's, whatever the roles say there that did not approve yet.
    fn is_owners(
        &self,
        config: &Config,
        (pr, open, live): (&PullRequestRef, &Open, &Live),
        said: &Said,
    ) -> Result<bool, GitHubError> {
        if open.asks_owner {
            return Ok(true);
        }
        let listed = self.looked.files.list(
            &*self.github,
            pr,
            Some(&live.sha),
            self.sends.clock.now(),
        )?;
        let words = Words {
            yes: &*self.yes,
            config,
        };
        words.is_owners(pr, listed.files(), said)
    }
}
