//! What GitHub's checks say of a run the machine's queue was asked for.

use std::collections::BTreeMap;
use std::fmt;

use co_core::{Ci, NamedTests, Repo, RunRef, Sha};
use co_github::{Conclusion, GitHub, GitHubError, JobAttempt, RunEvent};
use co_run::Results;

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
    /// They ended without an answer, such as cancelled ones, or their log has none of the tests.
    Silent(RunRef),
    /// No pull request has the commit.
    Unseen,
}

/// The jobs' answer to a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The workflow run.
    pub run: RunRef,
    /// The tests that failed; none when all passed.
    pub failed: Vec<String>,
}

impl fmt::Display for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.failed.is_empty() {
            write!(f, "passed on GitHub, on Linux: {}", self.run)
        } else {
            write!(
                f,
                "failed on GitHub, on Linux: {}: {}",
                self.failed.join(", "),
                self.run
            )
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
                if jobs.get(&job.name).is_none_or(|known| known.attempt < job.attempt) {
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
    fn tests<'j>(&self, jobs: &'j BTreeMap<String, JobAttempt>) -> Option<&'j JobAttempt> {
        jobs.get(self.ci.tests.as_ref()?)
    }

    fn of(&self, run: RunRef, jobs: &BTreeMap<String, JobAttempt>, github: &dyn GitHub) -> Result<Said, GitHubError> {
        let check = jobs.get(&self.ci.check).and_then(|job| job.conclusion.as_ref());
        if check == Some(&Conclusion::Success) {
            return Ok(Said::Answered(Answer {
                run,
                failed: Vec::new(),
            }));
        }
        // Its log tells a test that passed from one that no job ran.
        let named = NamedTests::of(self.command);
        if let (Some(named), Some(tests)) = (&named, self.tests(jobs)) {
            match tests.conclusion {
                None => return Ok(Said::Going(run)),
                Some(Conclusion::Success | Conclusion::Failure) => {
                    let log = github.job_log(self.repo, tests.id)?;
                    return Ok(match Results::of(named, &log) {
                        Some(Results { failed, .. }) => Said::Answered(Answer { run, failed }),
                        None => Said::Silent(run),
                    });
                }
                Some(_) => return Ok(Said::Silent(run)),
            }
        }
        if check.is_none() {
            return Ok(Said::Going(run));
        }
        let red = jobs
            .values()
            .filter(|job| job.name != self.ci.check && job.conclusion == Some(Conclusion::Failure))
            .map(|job| job.name.clone())
            .collect::<Vec<_>>();
        Ok(if red.is_empty() {
            Said::Silent(run)
        } else {
            Said::Red { run, jobs: red }
        })
    }
}
