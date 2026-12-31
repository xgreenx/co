//! Who has yet to say that the decision of the owner by which a request is to merge covers it, as GitHub and the store tell
//! it at a commit. The reviewers' calls, the word to the author and the daily notice of approved requests read it here.

use std::fmt;

use co_core::{
    Changed,
    Config,
    DecisionId,
    Group,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    company::OWNER,
};
use co_github::{
    FileDiff,
    GitHubError,
};
use co_store::task::{
    LinkedRequest,
    Pin,
    Said,
    Task,
    Uncovered,
};

/// Who knows what a decision of the owner says of a request, and what the company's reviews say of a pinned line.
pub trait KnowsYes: Send + Sync {
    /// Whether `id` holds for the merge of `pr` and does not link it, so that others say whether its words cover it.
    fn asks_covers(&self, pr: &PullRequestRef, id: DecisionId) -> Result<bool, Refusal>;

    /// Whether `id` holds for the merge of `pr`, whoever has yet to say what of it.
    fn holds(&self, pr: &PullRequestRef, id: DecisionId) -> Result<bool, Refusal>;

    /// What the facts say of the pinned line that a change of `files` in `repo` moves.
    fn pin(&self, repo: &Repo, files: &[FileDiff]) -> Result<Pin, GitHubError>;
}

/// What tells whose merge a request is and whose word it lacks.
pub(crate) struct Words<'a> {
    pub(crate) yes: &'a dyn KnowsYes,
    pub(crate) config: &'a Config,
}

/// The decision by which a request is to merge, and each role that has yet to say that it covers the change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unsaid {
    pub(crate) id: DecisionId,
    pub(crate) roles: Vec<Uncovered>,
}

impl Unsaid {
    /// Itself with the roles alone that said no; none where nobody did.
    pub(crate) fn denied(mut self) -> Option<Unsaid> {
        self.roles.retain(Uncovered::is_denied);
        (!self.roles.is_empty()).then_some(self)
    }
}

impl fmt::Display for Unsaid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let roles: Vec<String> = self.roles.iter().map(ToString::to_string).collect();
        write!(f, "{OWNER}'s decision {}: {}", self.id, roles.join("; "))
    }
}

impl Words<'_> {
    /// Whether the merge of `pr`, which changes `files`, is the owner's, whatever the roles say that did not approve yet, by
    /// what the others `said`. A proven move of a pinned line is the company's.
    pub(crate) fn is_owners(
        &self,
        pr: &PullRequestRef,
        files: Option<&[FileDiff]>,
        said: &Said,
    ) -> Result<bool, GitHubError> {
        let table = &self.config.approvals.merge;
        let listed = files.unwrap_or_default();
        let changed: Vec<Changed<'_>> = listed.iter().map(Changed::from).collect();
        if !said.is_owners(table, &pr.repo, &changed) {
            return Ok(false);
        }
        let ruling = said.ruled(table, &pr.repo, files, |files| {
            self.yes.pin(&pr.repo, files)
        })?;
        Ok(ruling.is_owners())
    }

    /// The roles that may still leave the merge of `pr`, which changes `files`, to the company, by what the approves `said`. None
    /// for a proven move of a pinned line, which waits for no check.
    pub(crate) fn awaited(
        &self,
        pr: &PullRequestRef,
        files: Option<&[FileDiff]>,
        said: &Said,
    ) -> Result<Vec<Group>, GitHubError> {
        let table = &self.config.approvals.merge;
        let ruling = said.ruled(table, &pr.repo, files, |files| {
            self.yes.pin(&pr.repo, files)
        })?;
        if !ruling.is_owners() {
            return Ok(Vec::new());
        }
        let files = files.unwrap_or_default();
        let changed: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        Ok(said.awaited(table, &pr.repo, &changed))
    }

    /// Who has yet to say at `head` that the decision which `pr` of `task` names covers it, by what the approves there
    /// `said`; `files` are asked for only then. None where it names none, where the decision links it or holds no longer,
    /// where the merge is the company's, and for one from outside, which its opener merges.
    pub(crate) fn unsaid<F: AsRef<[FileDiff]>>(
        &self,
        task: &Task,
        (pr, head): (&PullRequestRef, &Sha),
        said: &Said,
        files: impl FnOnce() -> Result<Option<F>, GitHubError>,
    ) -> Result<Option<Unsaid>, Refusal> {
        let named = task.request(pr).and_then(LinkedRequest::decision);
        let Some(id) = named.filter(|_| !task.outside.contains_key(pr)) else {
            return Ok(None);
        };
        if !self.yes.asks_covers(pr, id)? {
            return Ok(None);
        }
        let files = files().map_err(Refusal::of)?;
        let files = files.as_ref().map(AsRef::as_ref);
        if !self.is_owners(pr, files, said).map_err(Refusal::of)? {
            return Ok(None);
        }
        let own = |member: &str| task.self_reviewer(pr) == Some(member);
        let roles = task.uncovered(&pr.into(), (head, id), &self.config.roles, own);
        Ok((!roles.is_empty()).then_some(Unsaid { id, roles }))
    }
}
