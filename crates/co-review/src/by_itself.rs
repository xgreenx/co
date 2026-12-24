//! Whether a merge line merges by itself: the judge of `co pr merge`, and what leaves a request to a person.

use std::collections::BTreeSet;
use std::slice;

use co_core::{At, ByHand, Changed, Conclusion, PrState, PullRequestRef, Refusal, Repo, RunRef, Sha};
use co_github::{Committed, GitHub, GitHubError, JobAttempt, Login, MergeStatus, Note, RequiredChecks, Touched};
use co_messages::messages::record::{ByItself, MergeLine};
use co_store::task::Tasks as _;
use thiserror::Error;

use crate::company::{Company, CompanyError};
use crate::merge::{MergeRequest, Stop};
use crate::state::State;

/// Who tells the merge lines.
pub trait MergeLines {
    /// Each member's last merge line on `pr`, but for an answered one.
    fn last(&self, pr: &PullRequestRef) -> Result<Vec<MergeLine>, Refusal>;
}

/// One thing that keeps a request from merging by itself.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Leaves {
    /// No task links it, so nobody is its author.
    #[error("no task links it")]
    Unlinked,
    /// Its author has no merge line open on it.
    #[error("its author has no merge line open on it")]
    NoLine,
    /// The last line of its author does not say that it may.
    #[error("its author's last merge line does not carry `--by-itself`")]
    NoWord,
    /// The line names no full commit.
    #[error("its merge line names no full commit: {0}")]
    NoCommit(String),
    /// It joins others, and those merge by hand.
    #[error("it is a joint request")]
    Joint,
    /// Another merges first.
    #[error("it merges after {0}, which is open")]
    After(PullRequestRef),
    /// The other will not merge.
    #[error("it merges after {0}, which was closed unmerged")]
    Closed(PullRequestRef),
    /// The other waits for it in turn.
    #[error("it merges after {0}, which waits for it")]
    Circle(PullRequestRef),
    /// The owner stopped all work.
    #[error("all work is {0}")]
    Work(String),
    /// GitHub has not worked out whether it merges.
    #[error("GitHub is working out whether it merges")]
    Unsettled,
    /// What `co pr merge` stops on, tells or gives to read.
    #[error("{}", .0.why)]
    Stop(Stop),
    /// The owner merges it.
    #[error("{0}")]
    Owner(Refusal),
    /// Its repository allows no merge of the kind it asks for.
    #[error("{0}")]
    Method(Refusal),
    /// The settings leave it to a person.
    #[error("{0}")]
    ByHand(ByHand),
    /// Its branch is in another repository, whose people push to it.
    #[error("its branch is of a fork")]
    Fork,
    /// A commit of it is by another account than the company's.
    #[error("commit {sha} is by {}", .by.as_ref().map_or("no account GitHub knows".to_owned(), Login::to_string))]
    Commit {
        /// The commit.
        sha: Sha,
        /// Its author's account.
        by: Option<Login>,
    },
    /// One of the repository's people wrote on it, whenever that was.
    #[error("{by} wrote on it: {url}")]
    Person {
        /// Who.
        by: Login,
        /// What they wrote.
        url: String,
    },
    /// Somebody else, or another program, wrote on it since its head.
    #[error("{by} wrote on it since its head: {url}")]
    Stranger {
        /// Who.
        by: Login,
        /// What they wrote.
        url: String,
    },
    /// GitHub does not list its head among its commits, so nobody knows what was written since.
    #[error("GitHub does not list {0} among its commits")]
    Headless(Sha),
    /// The repository requires no check, or none ran at its head.
    #[error("no check is required of it, or none ran at its head")]
    Unchecked,
    /// The branch it goes into is red, and stays so until a run of the same workflow passes there.
    #[error("{branch} is red: the job \"{job}\" failed, {run}")]
    Red {
        /// The branch.
        branch: String,
        /// The job.
        job: String,
        /// Its run.
        run: RunRef,
    },
}

impl Leaves {
    /// Each workflow whose last run on the default branch of `repo` that says something of its files failed, where the
    /// checks `gates` are required. A run that got no machine says nothing, nor one that goes on with no job failed. A
    /// job that is `spared` keeps nothing, and hides no older run while another job of its own did not pass.
    fn red(
        github: &impl GitHub,
        repo: &Repo,
        gates: &[String],
        spared: impl Fn(&str) -> bool,
    ) -> Result<Vec<Leaves>, GitHubError> {
        let branch = github.repo_default_branch(repo)?;
        let mut told = BTreeSet::new();
        let mut red = Vec::new();
        for run in github.pushed_runs(repo, &branch)? {
            if told.contains(&run.path) {
                continue;
            }
            if run.conclusion != Some(Conclusion::Success) {
                let jobs = github.job_attempts(repo, run.id)?;
                let failed = run.red(&jobs, gates);
                if failed.is_empty() {
                    continue;
                }
                let keeps = failed.into_iter().find(|job| !spared(&job.name));
                let settles = |job: &JobAttempt| {
                    let passed = matches!(job.conclusion, Some(Conclusion::Success | Conclusion::Skipped));
                    passed || spared(&job.name) || gates.contains(&job.name)
                };
                let mut newest = jobs.iter().filter(|job| job.attempt == run.attempt);
                if keeps.is_none() && !newest.all(settles) {
                    continue;
                }
                red.extend(keeps.map(|job| Leaves::Red {
                    branch: branch.clone(),
                    job: job.name.clone(),
                    run: RunRef {
                        repo: repo.clone(),
                        id: run.id,
                    },
                }));
            }
            told.insert(run.path);
        }
        Ok(red)
    }

    /// What is not the company's own among those who `touched` a request whose head is `head`.
    fn touched(touched: &Touched, head: &Sha) -> Vec<Leaves> {
        let foreign = touched.commits.iter().filter(|commit| {
            let ours = |by: &Login| by.is_app() || by.is_owner();
            !commit.by.as_ref().is_some_and(ours)
        });
        let mut leaves: Vec<Leaves> = foreign
            .map(|Committed { sha, by, .. }| Leaves::Commit {
                sha: sha.clone(),
                by: by.clone(),
            })
            .collect();
        let made = touched.commits.iter().find(|commit| commit.sha == *head);
        if made.is_none() {
            leaves.push(Leaves::Headless(head.clone()));
        }
        let since = made.map(|commit| commit.at);
        leaves.extend(touched.notes.iter().filter_map(|note| Leaves::note(note, since)));
        leaves
    }

    /// What `note` leaves, where the head was made at `head`.
    fn note(note: &Note, head: Option<At>) -> Option<Leaves> {
        let (by, url) = (note.author.clone(), note.url.clone());
        match note {
            _ if note.asks() => Some(Leaves::Person { by, url }),
            _ if note.ours() || !note.says || head.is_some_and(|head| note.since() < head) => None,
            _ => Some(Leaves::Stranger { by, url }),
        }
    }
}

/// What was found of one request.
#[derive(Clone, Debug)]
pub struct Found {
    /// The line that may merge it by itself; none without one.
    pub line: Option<MergeLine>,
    /// All that keeps it from merging by itself; it may where there is nothing.
    pub leaves: Vec<Leaves>,
}

impl Company<'_> {
    /// Whether `pr` merges by itself now, by the last line of its author that `lines` tells and everything `github` and
    /// the store hold against it. An error is a read that failed, and then it does not.
    pub fn by_itself(
        &mut self,
        github: &impl GitHub,
        lines: &impl MergeLines,
        pr: &PullRequestRef,
    ) -> Result<Found, CompanyError> {
        let url = pr.to_string();
        let listing = self.store.tasks()?;
        let Some(task) = listing.task_of(&url) else {
            return Ok(Found {
                line: None,
                leaves: vec![Leaves::Unlinked],
            });
        };
        let author = task.prs.get(&url);
        let line = lines.last(pr)?.into_iter().rfind(|line| Some(&line.by) == author);
        let Some(line) = line else {
            return Ok(Found {
                line: None,
                leaves: vec![Leaves::NoLine],
            });
        };
        let mut leaves = Vec::new();
        match &line.by_itself {
            Some(ByItself { after }) => leaves.extend(Self::after(github, lines, pr, after)?),
            None => leaves.push(Leaves::NoWord),
        }
        if line.joint {
            leaves.push(Leaves::Joint);
        }
        if let Some(hold) = &self.staff()?.hold {
            leaves.push(Leaves::Work(hold.to_string()));
        }
        match line.sha.parse::<Sha>() {
            Ok(sha) => {
                let tags = task.tags.get(&url).map(Vec::as_slice).unwrap_or_default();
                leaves.extend(self.judged(github, &line, sha, tags)?);
            }
            Err(_) => leaves.push(Leaves::NoCommit(line.sha.clone())),
        }
        Ok(Found {
            line: Some(line),
            leaves,
        })
    }

    /// What `line`'s request leaves to a person at the head `sha`, tagged with the importances `tags`.
    fn judged(
        &mut self,
        github: &impl GitHub,
        line: &MergeLine,
        sha: Sha,
        tags: &[String],
    ) -> Result<Vec<Leaves>, CompanyError> {
        let pr = &line.pr;
        let request = MergeRequest {
            pr: pr.clone(),
            sha,
            joint: line.joint,
            unnamed: line.unnamed.clone(),
            read: None,
        };
        let state = self.state(github, pr)?;
        state.holds.as_ref().map_err(Refusal::clone)?;
        let mut leaves: Vec<Leaves> = Vec::new();
        match self.company_merges(github, &request, &state) {
            Ok(()) => {}
            Err(CompanyError::Refused(why)) => leaves.push(Leaves::Owner(why)),
            Err(error) => return Err(error),
        }
        leaves.extend(self.stops(github, &request, &state)?.into_iter().map(Leaves::Stop));
        let State { standing, .. } = &state;
        if standing.merge.status == MergeStatus::Unknown {
            leaves.push(Leaves::Unsettled);
        }
        leaves.extend(self.method(&request, &standing.merge).err().map(Leaves::Method));
        let ci = &standing.ci;
        if ci.required.is_empty() || matches!(ci.required_checks(), RequiredChecks::Absent(_)) {
            leaves.push(Leaves::Unchecked);
        }
        if ci.cross {
            leaves.push(Leaves::Fork);
        }
        let files = match github.pr_files(pr) {
            Err(GitHubError::Capped { .. }) => Vec::new(),
            read => read?,
        };
        let files: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        let table = &self.config.approvals.merge;
        let spared = |job: &str| table.spares(&pr.repo, job, &files);
        leaves.extend(Leaves::red(github, &pr.repo, &ci.required, spared)?);
        let by_hand = table.by_hand(&pr.repo, &files, tags.iter().map(String::as_str));
        leaves.extend(by_hand.map(Leaves::ByHand));
        leaves.extend(Leaves::touched(&github.touched(pr)?, &request.sha));
        Ok(leaves)
    }

    /// What the requests `after`, which merge before `pr`, still keep it waiting for.
    fn after(
        github: &impl GitHub,
        lines: &impl MergeLines,
        pr: &PullRequestRef,
        after: &[PullRequestRef],
    ) -> Result<Vec<Leaves>, CompanyError> {
        let states = github.pr_states(after)?;
        let mut leaves = Vec::new();
        for other in after {
            let unread = || Refusal::new(format!("GitHub shows no {other}, which {pr} merges after."));
            leaves.extend(match states.get(other).ok_or_else(unread)? {
                PrState::Merged => None,
                PrState::Closed => Some(Leaves::Closed(other.clone())),
                PrState::Open if Self::waits_for(lines, other, pr)? => Some(Leaves::Circle(other.clone())),
                PrState::Open => Some(Leaves::After(other.clone())),
            });
        }
        Ok(leaves)
    }

    /// Whether `other` merges after `pr` by the merge lines, itself or through those it merges after.
    fn waits_for(lines: &impl MergeLines, other: &PullRequestRef, pr: &PullRequestRef) -> Result<bool, Refusal> {
        let mut left = slice::from_ref(other).to_vec();
        let mut seen = BTreeSet::new();
        while let Some(next) = left.pop() {
            if next == *pr {
                return Ok(true);
            }
            if seen.insert(next.clone()) {
                let words = lines.last(&next)?.into_iter().filter_map(|line| line.by_itself);
                left.extend(words.flat_map(|word| word.after));
            }
        }
        Ok(false)
    }
}
