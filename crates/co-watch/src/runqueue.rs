//! What GitHub's checks say of a run the machine's queue was asked for.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    Repo,
    RunRef,
    Sha,
};
use co_github::{
    Conclusion,
    GitHub,
    GitHubError,
    JobAttempt,
    RunEvent,
};
use co_run::{
    Ci,
    Hosted,
    HostedEnd,
    NamedTests,
};

use crate::{
    listed::FirstFew,
    runwatch::{
        JobLog,
        Results,
    },
};

/// How many tests an answer names.
const FEW: usize = 3;

/// A command whose commit GitHub's jobs may have tested.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// The jobs that answer it.
    pub ci: &'a Ci,
    /// The repository.
    pub repo: &'a Repo,
    /// The commit its files are.
    pub commit: &'a Sha,
    /// The command's words.
    pub command: &'a [String],
}

/// What the jobs say of a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// They answer it, so nothing has to run here.
    Answered(Answer),
    /// They have not ended yet.
    Going(RunRef),
    /// Jobs failed, and which part of the command that is only a run tells.
    Red {
        /// The workflow run.
        run: RunRef,
        /// The failed jobs.
        jobs: Vec<String>,
    },
    /// They ended without an answer, such as cancelled ones, or their log lacks a test that the command picks.
    Silent(RunRef),
    /// No pull request has the commit.
    Unseen,
}

/// The jobs' answer to a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The workflow run.
    pub run: RunRef,
    /// How the tests that the command picks ended; none for a command that picks none, whose jobs all passed.
    pub tests: Option<Results>,
}

impl Answer {
    /// Whether the command passed: every job, or each test that it picks.
    pub fn passed(&self) -> bool {
        self.tests
            .as_ref()
            .is_none_or(|tests| tests.failed.is_empty())
    }
}

impl fmt::Display for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "on GitHub, on Linux, with the commit merged into its base, {}",
            self.ended()
        )
    }
}

impl Answer {
    /// How the tests ended, and the workflow run that tells it.
    pub fn ended(&self) -> impl fmt::Display {
        Ended(self)
    }
}

/// How the tests of an answer ended.
struct Ended<'a>(&'a Answer);

impl fmt::Display for Ended<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let answer = self.0;
        match &answer.tests {
            None => f.write_str("every job passed")?,
            Some(Results { passed, .. }) if answer.passed() => write!(
                f,
                "these passed: {}",
                FirstFew::<FEW>::of(passed.iter().cloned())
            )?,
            Some(Results { failed, .. }) => write!(
                f,
                "these failed: {}",
                FirstFew::<FEW>::of(failed.iter().cloned())
            )?,
        }
        write!(f, ": {}", answer.run)
    }
}

impl Said {
    /// What the log of the job `tests` of `run` says of those that `named` picks.
    fn listed(
        run: RunRef,
        tests: &JobAttempt,
        named: &NamedTests,
        github: &dyn GitHub,
    ) -> Result<Said, GitHubError> {
        let failed = match tests.conclusion {
            None => return Ok(Said::Going(run)),
            Some(Conclusion::Success) => false,
            Some(Conclusion::Failure) => true,
            Some(_) => return Ok(Said::Silent(run)),
        };
        let log = github.job_log(&run.repo, tests.id)?;
        let Some(results) = JobLog(&log).results(named) else {
            return Ok(Said::Silent(run));
        };
        // What failed may be a part of the crates that the log does not list, such as the tests in their texts.
        if failed && results.failed.is_empty() && named.whole_crates() {
            return Ok(Said::Red {
                run,
                jobs: vec![tests.name.clone()],
            });
        }
        Ok(Said::Answered(Answer {
            run,
            tests: Some(results),
        }))
    }

    /// What the jobs of `hosted` say of the tests that `command` picks, whose `commit` a branch of its own holds in `repo`.
    pub fn of_pushed(
        hosted: &Hosted,
        (repo, commit): (&Repo, &Sha),
        command: &[String],
        github: &dyn GitHub,
    ) -> Result<Said, GitHubError> {
        let Some(named) = NamedTests::of(command) else {
            return Ok(Said::Unseen);
        };
        for run in github.head_runs(repo, commit)? {
            let attempts = github.job_attempts(repo, run.id)?;
            // Of the jobs that stand in for one another the last that had a machine ran the tests.
            let listing = hosted.jobs.iter().filter_map(|name| {
                let tries = attempts.iter().filter(|job| job.name == *name);
                tries.max_by_key(|job| job.attempt)
            });
            let run = RunRef {
                repo: repo.clone(),
                id: run.id,
            };
            let listing: Vec<_> = listing.collect();
            if let Some(tests) = listing.iter().rfind(|job| job.machine) {
                return Said::listed(run, tests, &named, github);
            }
            if listing.iter().any(|job| job.conclusion.is_none()) {
                return Ok(Said::Going(run));
            }
            if !listing.is_empty() {
                return Ok(Said::Silent(run));
            }
        }
        Ok(Said::Unseen)
    }

    /// How a run on GitHub's Mac ended by it; none while more is to come.
    pub fn ends(&self) -> Option<HostedEnd> {
        match self {
            Said::Answered(answer) => {
                let mut says = format!("on GitHub's Mac, {}", answer.ended());
                if let Some(tests) = &answer.tests {
                    says.push_str(&format!("\n{tests}"));
                }
                Some(HostedEnd {
                    passed: answer.passed(),
                    says,
                })
            }
            Said::Red { run, .. } | Said::Silent(run) => Some(HostedEnd {
                passed: false,
                says: format!("on GitHub's Mac the tests gave no result: {run}"),
            }),
            Said::Going(_) | Said::Unseen => None,
        }
    }
}

impl Asked<'_> {
    /// What the jobs of the commit's newest run for a pull request say.
    pub fn said(&self, github: &dyn GitHub) -> Result<Said, GitHubError> {
        let runs = github.head_runs(self.repo, self.commit)?;
        let mut runs: Vec<_> = runs
            .iter()
            .filter(|run| run.event == RunEvent::PullRequest)
            .map(|run| run.id)
            .collect();
        runs.sort_unstable_by(|a, b| b.cmp(a));
        for id in runs {
            let mut jobs = BTreeMap::<String, JobAttempt>::new();
            for job in github.job_attempts(self.repo, id)? {
                if jobs
                    .get(&job.name)
                    .is_none_or(|known| known.attempt < job.attempt)
                {
                    jobs.insert(job.name.clone(), job);
                }
            }
            // A repository has other workflows, whose runs say nothing of its tests.
            if jobs.contains_key(&self.ci.check) || self.tests(&jobs).is_some() {
                let run = RunRef {
                    repo: self.repo.clone(),
                    id,
                };
                return self.of(run, &jobs, github);
            }
        }
        Ok(Said::Unseen)
    }

    /// The job that lists each test.
    fn tests<'j>(
        &self,
        jobs: &'j BTreeMap<String, JobAttempt>,
    ) -> Option<&'j JobAttempt> {
        jobs.get(self.ci.tests.as_ref()?)
    }

    fn of(
        &self,
        run: RunRef,
        jobs: &BTreeMap<String, JobAttempt>,
        github: &dyn GitHub,
    ) -> Result<Said, GitHubError> {
        let check = jobs
            .get(&self.ci.check)
            .and_then(|job| job.conclusion.as_ref());
        // The log alone tells a test that passed from one that no job ran. Where no job lists the tests, a command for
        // whole crates goes by the check.
        let named = NamedTests::of(self.command)
            .filter(|named| self.ci.tests.is_some() || !named.whole_crates());
        if let Some(named) = named {
            let Some(tests) = self.tests(jobs) else {
                return Ok(Said::Silent(run));
            };
            return Said::listed(run, tests, &named, github);
        }
        if check == Some(&Conclusion::Success) {
            return Ok(Said::Answered(Answer { run, tests: None }));
        }
        if check.is_none() {
            return Ok(Said::Going(run));
        }
        let red = jobs
            .values()
            .filter(|job| {
                job.name != self.ci.check && job.conclusion == Some(Conclusion::Failure)
            })
            .map(|job| job.name.clone())
            .collect::<Vec<_>>();
        Ok(if red.is_empty() {
            Said::Silent(run)
        } else {
            Said::Red { run, jobs: red }
        })
    }
}
