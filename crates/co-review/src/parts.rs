//! The parts of a request: the rows of members that it carries, and the other requests that its head holds. One with parts of
//! several members, or that joins another request, is a joint one: a person merges it, by a merge commit where the repository
//! allows one.

use std::{
    borrow::Cow,
    collections::BTreeSet,
    sync::OnceLock,
};

use co_core::{
    PrState,
    PullRequestRef,
    RunRef,
    Sha,
};
use co_github::{
    GitHub,
    GitHubError,
    crowd::Change,
};
use co_store::{
    store::ReadStore,
    task::{
        Listing,
        Task,
        Tasks as _,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    state::{
        Standing,
        State,
    },
};

/// The other requests of its repository that a description links.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Linked {
    /// Those that the head joins: it holds a commit of each, the newest or not, and none of them merged.
    pub(crate) joined: Vec<PullRequestRef>,
    /// Those that GitHub does not show.
    pub(crate) unseen: Vec<PullRequestRef>,
}

/// The requests that one joins at one head, read from GitHub when somebody first asks and kept from then on.
#[derive(Clone, Debug, Default)]
pub(crate) struct Joins {
    /// The description of the one that joins, where an answer on it told it.
    text: Option<String>,
    linked: OnceLock<Linked>,
}

impl Joins {
    /// Those of a request with the description `text`.
    pub(crate) fn told(text: Option<String>) -> Joins {
        Joins {
            text,
            linked: OnceLock::new(),
        }
    }

    /// Those of `pr` at `sha`. A description that nobody told takes one call, and the requests that it links take more.
    pub(crate) fn of(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        sha: &Sha,
    ) -> Result<&Linked, CompanyError> {
        if let Some(linked) = self.linked.get() {
            return Ok(linked);
        }
        let linked = Linked::read(github, &self.description(github, pr)?, pr, sha)?;
        Ok(self.linked.get_or_init(|| linked))
    }

    /// The red run on the main branch that `pr` mends, as its description names it.
    pub(crate) fn mends(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<Option<RunRef>, GitHubError> {
        let change = Change {
            own: None,
            branch: None,
            files: &[],
            text: &self.description(github, pr)?,
        };
        Ok(change.mends())
    }

    /// The description of `pr`, which GitHub is asked for where nobody told it.
    fn description(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<Cow<'_, str>, GitHubError> {
        Ok(match &self.text {
            Some(text) => Cow::from(text),
            None => github.issue_text(pr)?.body.unwrap_or_default().into(),
        })
    }
}

impl Linked {
    fn read(
        github: &impl GitHub,
        text: &str,
        pr: &PullRequestRef,
        sha: &Sha,
    ) -> Result<Linked, CompanyError> {
        let others: BTreeSet<PullRequestRef> = PullRequestRef::linked(text)
            .filter(|other| other.repo == pr.repo && other != pr)
            .collect();
        let mut linked = Linked::default();
        if others.is_empty() {
            return Ok(linked);
        }
        let others: Vec<PullRequestRef> = others.into_iter().collect();
        let asked: Vec<PullRequestRef> = others.iter().chain([pr]).cloned().collect();
        let mut heads = github.heads(&asked)?.whole()?;
        let base = heads.remove(pr).map(|own| own.base);
        for other in others {
            let Some(head) = heads.remove(&other) else {
                linked.unseen.push(other);
                continue;
            };
            // The commits of a merged one come in with the main branch.
            if head.state == PrState::Merged {
                continue;
            }
            // It stands on this one, which merges first by itself.
            if !head.fork && base.as_ref() == Some(&head.branch) {
                continue;
            }
            // A head that holds any commit of a request holds its oldest.
            let oldest = github.pr_commits(&other)?.into_iter().next();
            if let Some(oldest) = oldest
                && github.contains(&other.repo, &oldest, sha.as_str())?
            {
                linked.joined.push(other);
            }
        }
        Ok(linked)
    }
}

impl State {
    /// That none of the requests which it joins counts as merged with it; none where it joins none, or merges by a merge commit.
    pub(crate) fn unmerged_parts(
        &self,
        github: &impl GitHub,
    ) -> Result<Option<String>, CompanyError> {
        let Standing { pr, merge, .. } = &self.standing;
        let leaves = !merge.methods.merge && self.joins_others(github)?;
        Ok(leaves.then(|| {
            format!(
                "None of the requests that {pr} joins counts as merged with it: {} allows no merge commit.",
                pr.repo
            )
        }))
    }

    /// Whether it is a joint request. GitHub is asked only of one without rows of several members.
    pub(crate) fn is_joint(&self, github: &impl GitHub) -> Result<bool, CompanyError> {
        Ok(self.is_of_several || self.joins_others(github)?)
    }

    /// Whether its head joins another request.
    fn joins_others(&self, github: &impl GitHub) -> Result<bool, CompanyError> {
        let standing = &self.standing;
        let linked = self.joins.of(github, &standing.pr, &standing.ci.head)?;
        Ok(!linked.joined.is_empty())
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Whether several members took open rows that `pr` is for, whichever of the tasks they are of.
    pub(crate) fn is_of_several(
        &self,
        listing: &Listing,
        pr: &PullRequestRef,
    ) -> Result<bool, CompanyError> {
        let rows = |task: &&Task| task.request(pr).map_or(0, |one| one.last_rows().len());
        let tasks: Vec<&Task> = listing.iter().filter(|task| rows(task) > 0).collect();
        if tasks.iter().map(rows).sum::<usize>() < 2 {
            return Ok(false);
        }
        let mut takers = BTreeSet::new();
        for task in tasks {
            let plan = self.store.as_ref().plan(task.id.as_str())?;
            takers.extend(task.takers(pr, &plan));
        }
        Ok(takers.len() > 1)
    }
}
