//! A commit of a repository on GitHub, and GitHub's word that it is on that repository's main and that its files passed
//! the checks.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    slice,
};

use co_core::{
    Conclusion,
    PullRequestRef,
    Refuses,
    Repo,
    Sha,
};
use thiserror::Error;

use super::{
    GitHub,
    actions::{
        ActionsRun,
        Landed,
        RunEvent,
    },
    error::GitHubError,
    gate::{
        Gate,
        NO_MACHINE,
        Tested,
    },
};

/// The checks that prove a commit.
const CHECKS: Checks = Checks {
    path: ".github/workflows/ci.yml",
    gate: Gate("ci"),
};
/// The check that says on a request how the browsers' tests ended, which the gate waits for on main alone.
const BROWSERS: &str = "browsers";

/// Why a commit is not proven.
#[derive(Debug, Error)]
pub enum CommitError {
    /// GitHub did not answer.
    #[error(
        "GitHub did not say whether {commit} is on main with its checks passed: {error}"
    )]
    Unread {
        /// The commit asked about.
        commit: Commit,
        /// GitHub's answer.
        error: Box<GitHubError>,
    },
    /// Its repository's main does not hold it.
    #[error("{0} is not on its repository's main")]
    OffMain(Commit),
    /// A job of a run of its own on main failed.
    #[error("{0} is red on main: the job \"{1}\" failed")]
    Red(Commit, String),
    /// Its checks have not passed.
    #[error("{0} has no run of {checks} on main that ended in success, the newest: {1}", checks = CHECKS.path)]
    Unchecked(Commit, String),
    /// Nor do those before its merge prove it, and why not.
    #[error(
        "{0} has no run of {checks} on main that ended in success, the newest: {1}; nor do the checks before its merge prove it: {2}",
        checks = CHECKS.path
    )]
    Unproven(Commit, String, String),
}

impl Refuses for CommitError {}

/// On what a commit of main is proven.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    /// Its checks passed on main.
    Main,
    /// They have not ended there, and passed on the same files at the head of the request that brought it.
    Request(PullRequestRef),
}

impl fmt::Display for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Proof::Main => write!(f, "every check passed there"),
            Proof::Request(pr) => write!(
                f,
                "the checks there have not ended, but every one passed before the merge on the same files, at the head of \
                 {pr}"
            ),
        }
    }
}

/// A workflow whose run checks a commit.
struct Checks {
    /// Its file.
    path: &'static str,
    /// Its job that passes when the tests did.
    gate: Gate<'static>,
}

/// A commit of a repository on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    /// The repository.
    pub repo: Repo,
    /// The commit.
    pub rev: Sha,
}

/// Commits of a main branch, by how their checks stand.
#[derive(Debug, Default)]
pub struct Checked {
    /// Those that passed.
    pub passed: BTreeSet<Sha>,
    /// Those whose checks have not ended.
    pub under_way: BTreeSet<Sha>,
    /// Those of which a run ended without passing.
    pub fell: BTreeSet<Sha>,
}

impl Checked {
    /// Whether nothing passed at `rev` and nothing goes on there, but a run ended.
    pub fn failed(&self, rev: &Sha) -> bool {
        self.fell.contains(rev)
            && !self.passed.contains(rev)
            && !self.under_way.contains(rev)
    }

    /// The one of `later`, commits of main, newest first, to build a program of. One whose checks go on comes before an
    /// older one that passed; of several it is the oldest, for GitHub checks one commit of main at a time and drops one that
    /// waits for a newer one.
    pub fn to_build<'l>(&self, later: &'l [Sha]) -> Option<&'l Sha> {
        let passed = later.iter().position(|rev| self.passed.contains(rev));
        let newer = &later[..passed.unwrap_or(later.len())];
        let goes_on = newer.iter().rfind(|rev| self.under_way.contains(rev));
        goes_on.or(passed.map(|at| &later[at]))
    }
}

/// What a workflow's runs say of the files they tested.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// The [`Checks::gate`] passed in its newest attempt, and no job is red.
    Passed,
    /// This job failed.
    Red(String),
    /// Neither.
    Open {
        /// How the newest run stands: it waits, runs, or a job got no machine; `none` where there is no run.
        newest: String,
        /// Whether that one is over.
        ended: bool,
    },
}

impl Commit {
    /// The main branch of co's own repositories.
    pub const MAIN: &'static str = "main";

    /// The file of the workflow whose run checks a commit, as GitHub's events name it.
    pub fn checks() -> &'static str {
        let path = CHECKS.path;
        path.rsplit_once('/').map_or(path, |(_, file)| file)
    }

    /// How the checks of the newest commits of `repo`'s main stand. [`Commit::prove`] says of one for sure that it passed.
    pub fn checked_on_main(
        repo: &Repo,
        github: &(impl GitHub + ?Sized),
    ) -> Result<Checked, GitHubError> {
        let mut checked = Checked::default();
        for run in github.runs(repo, Commit::checks(), "push", Some(Commit::MAIN))? {
            match run.conclusion {
                Some(Conclusion::Success) => checked.passed.insert(run.head),
                None => checked.under_way.insert(run.head),
                Some(_) => checked.fell.insert(run.head),
            };
        }
        Ok(checked)
    }

    /// Its repository's address.
    pub fn url(&self) -> String {
        format!("https://github.com/{}", self.repo)
    }

    /// Refused unless GitHub says that the commit is on its repository's main and that its checks passed.
    pub fn prove(&self, github: &(impl GitHub + ?Sized)) -> Result<(), CommitError> {
        match self.on_main(github)? {
            Outcome::Passed => Ok(()),
            Outcome::Red(job) => Err(CommitError::Red(self.clone(), job)),
            Outcome::Open { newest, .. } => {
                Err(CommitError::Unchecked(self.clone(), newest))
            }
        }
    }

    /// The newest run on main of each workflow that did not pass at this commit, one that goes on among them, in the order of
    /// their files.
    pub fn unpassed(
        &self,
        github: &(impl GitHub + ?Sized),
    ) -> Result<Vec<ActionsRun>, GitHubError> {
        let runs = github.head_runs(&self.repo, &self.rev)?;
        let mut newest = BTreeMap::new();
        for run in self.on_main_among(&runs) {
            newest.entry(run.workflow()).or_insert(run);
        }
        Ok(newest
            .into_values()
            .filter(|run| !run.passed())
            .cloned()
            .collect())
    }

    /// Its runs among `runs` on main, from its repository and no fork, newest first.
    fn on_main_among<'a>(&self, runs: &'a [ActionsRun]) -> Vec<&'a ActionsRun> {
        let mut found: Vec<_> = runs
            .iter()
            .filter(|run| run.head_repo == self.repo.as_str() && run.head_sha == self.rev)
            .filter(|run| {
                run.head_branch == Commit::MAIN && run.event != RunEvent::PullRequest
            })
            .collect();
        found.sort_by_key(|run| Reverse(run.id));
        found
    }

    /// What its checks on main say; refused where the commit is not there.
    fn on_main(&self, github: &(impl GitHub + ?Sized)) -> Result<Outcome, CommitError> {
        let unread = |error| CommitError::Unread {
            commit: self.clone(),
            error: Box::new(error),
        };
        if !github
            .contains(&self.repo, &self.rev, Commit::MAIN)
            .map_err(unread)?
        {
            return Err(CommitError::OffMain(self.clone()));
        }
        let runs = github.head_runs(&self.repo, &self.rev).map_err(unread)?;
        self.outcome(&runs, github).map_err(unread)
    }

    /// The same, but that a commit whose checks on main have not ended is also proven by those that passed on its very files
    /// before the merge, at the head of the request that brought it. A red job on main, or checks that ended there without
    /// having passed, refuse it whatever passed before.
    pub fn prove_early(
        &self,
        github: &(impl GitHub + ?Sized),
    ) -> Result<Proof, CommitError> {
        let newest = match self.on_main(github)? {
            Outcome::Passed => return Ok(Proof::Main),
            Outcome::Red(job) => return Err(CommitError::Red(self.clone(), job)),
            Outcome::Open {
                newest,
                ended: true,
            } => return Err(CommitError::Unchecked(self.clone(), newest)),
            Outcome::Open { newest, .. } => newest,
        };
        let unread = |error| CommitError::Unread {
            commit: self.clone(),
            error: Box::new(error),
        };
        let landed = |rev: &Sha| -> Result<Option<Landed>, CommitError> {
            let merged = github
                .merged(&self.repo, rev.as_str(), None)
                .map_err(unread)?;
            Ok(merged.into_iter().next().filter(|one| one.commit == *rev))
        };
        let Some(Landed {
            tree,
            parent: Some(parent),
            pr: Some(pr),
            ..
        }) = landed(&self.rev)?
        else {
            return Err(CommitError::Unchecked(self.clone(), newest));
        };
        let unproven =
            |why: String| CommitError::Unproven(self.clone(), newest.clone(), why);
        let checks = github.checks(slice::from_ref(&pr)).map_err(unread)?;
        let Some(ci) = checks.whole().map_err(unread)?.remove(&pr) else {
            return Err(unproven(format!("GitHub does not tell the checks of {pr}")));
        };
        let missing = [CHECKS.gate.0, BROWSERS]
            .into_iter()
            .find(|name| !ci.has_passed(name));
        if let Some(name) = missing {
            return Err(unproven(format!(
                "`{name}` has not passed at the head of {pr}"
            )));
        }
        // GitHub tests a request as merged into main: that is its head alone where the head holds main's last commit.
        if !github
            .contains(&self.repo, &parent, ci.head.as_str())
            .map_err(unread)?
        {
            return Err(unproven(format!(
                "the head of {pr} lacks {parent}, the commit before it on main"
            )));
        }
        if landed(&ci.head)?.is_none_or(|head| head.tree != tree) {
            return Err(unproven(format!("{pr} had other files at its head")));
        }
        Ok(Proof::Request(pr))
    }

    /// What [`CHECKS`] say of this commit's files, from the newest of their `runs` on main back: the first that passed or
    /// has a red job tells.
    fn outcome(
        &self,
        runs: &[ActionsRun],
        github: &(impl GitHub + ?Sized),
    ) -> Result<Outcome, GitHubError> {
        let mut newest = None;
        let checks = self.on_main_among(runs).into_iter();
        for run in checks.filter(|run| run.path == CHECKS.path) {
            let attempts = github.job_attempts(&self.repo, run.id)?;
            let stands = match CHECKS.gate.tested(run.attempt, &attempts) {
                Tested::Red(job) => return Ok(Outcome::Red(job)),
                Tested::Passed => return Ok(Outcome::Passed),
                Tested::NoMachine if run.completed() => NO_MACHINE.to_owned(),
                Tested::NoMachine | Tested::Open => run.state(),
            };
            newest.get_or_insert((stands, run.completed()));
        }
        let (newest, ended) = newest.unwrap_or_else(|| ("none".to_owned(), false));
        Ok(Outcome::Open { newest, ended })
    }
}

impl fmt::Display for Commit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.repo, self.rev)
    }
}
