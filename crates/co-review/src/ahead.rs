//! What the judgements of several requests have in common, read once for all of them.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    time::Instant,
};

use co_core::{
    At,
    PullRequestRef,
    Repo,
};
use co_github::{
    ByPr,
    Ci,
    GitHub,
    GitHubError,
    JobAttempt,
    LastCheck,
    Look,
    WorkflowRun,
};
use co_store::store::ReadStore;

use crate::company::Company;

/// What was read of GitHub before the first of several requests is judged. What it does not hold, a judgement reads itself;
/// the empty one holds nothing. Its answers are as old as itself, so what merges is judged once more without it.
#[derive(Debug, Default)]
pub struct Ahead {
    /// When the requests were asked for.
    asked: Option<(At, Instant)>,
    checks: ByPr<Ci>,
    looks: ByPr<Look>,
    branches: Kept<Repo, String>,
    branch_checks: Kept<(Repo, String), Vec<LastCheck>>,
    runs: Kept<(Repo, String), Vec<WorkflowRun>>,
    jobs: Kept<(Repo, u64), Vec<JobAttempt>>,
}

/// Answers by what was asked.
#[derive(Debug)]
struct Kept<K, V>(RefCell<BTreeMap<K, V>>);

impl<K, V> Default for Kept<K, V> {
    fn default() -> Kept<K, V> {
        Kept(RefCell::default())
    }
}

impl<K: Ord, V: Clone> Kept<K, V> {
    /// The answer for `key`, which `read` reads the first time. One that failed is not kept.
    fn get(
        &self,
        key: K,
        read: impl FnOnce() -> Result<V, GitHubError>,
    ) -> Result<V, GitHubError> {
        if let Some(kept) = self.0.borrow().get(&key) {
            return Ok(kept.clone());
        }
        let answer = read()?;
        self.0.borrow_mut().insert(key, answer.clone());
        Ok(answer)
    }
}

/// A request as it was read ahead.
pub(crate) struct Stood {
    /// When it was asked for, by the store's clock and by the machine's.
    pub(crate) asked: (At, Instant),
    pub(crate) ci: Ci,
    pub(crate) look: Look,
}

impl Ahead {
    /// `pr` where both answers tell of one head: a push can fall between them.
    pub(crate) fn stood(&self, pr: &PullRequestRef) -> Option<Stood> {
        let (ci, look) = (self.checks.get(pr)?, self.looks.get(pr)?);
        (ci.head == look.tips.head).then_some(Stood {
            asked: self.asked?,
            ci: ci.clone(),
            look: look.clone(),
        })
    }

    /// The default branch of `repo`.
    pub(crate) fn branch(
        &self,
        github: &impl GitHub,
        repo: &Repo,
    ) -> Result<String, GitHubError> {
        self.branches
            .get(repo.clone(), || github.repo_default_branch(repo))
    }

    /// How each check of `branch` of `repo` last ended.
    pub(crate) fn branch_checks(
        &self,
        github: &impl GitHub,
        repo: &Repo,
        branch: &str,
    ) -> Result<Vec<LastCheck>, GitHubError> {
        self.branch_checks
            .get((repo.clone(), branch.to_owned()), || {
                github.branch_checks(repo, branch)
            })
    }

    /// The runs of `workflow` that a push to `branch`, the default one of `repo`, started.
    pub(crate) fn runs(
        &self,
        github: &impl GitHub,
        (repo, branch): (&Repo, &str),
        workflow: &str,
    ) -> Result<Vec<WorkflowRun>, GitHubError> {
        self.runs.get((repo.clone(), workflow.to_owned()), || {
            github.runs(repo, workflow, "push", Some(branch))
        })
    }

    /// The jobs of the run `run`.
    pub(crate) fn jobs(
        &self,
        github: &impl GitHub,
        repo: &Repo,
        run: u64,
    ) -> Result<Vec<JobAttempt>, GitHubError> {
        self.jobs
            .get((repo.clone(), run), || github.job_attempts(repo, run))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// How `prs` stand, asked of `github` in one go. Where that fails each of them is asked for alone.
    pub fn ahead(&self, github: &impl GitHub, prs: &[PullRequestRef]) -> Ahead {
        let asked = (At::from(self.store.as_ref().now()), Instant::now());
        let read = github
            .checks(prs)
            .and_then(|checks| Ok((checks, github.looks(prs)?)));
        match read {
            // One that was not read is asked for alone, as one that is not here.
            Ok((checks, looks)) => Ahead {
                asked: Some(asked),
                checks: checks.apart().0,
                looks: looks.apart().0,
                ..Ahead::default()
            },
            Err(error) => {
                tracing::warn!(%error, "co_review::ahead: the requests are read one by one");
                Ahead::default()
            }
        }
    }
}
