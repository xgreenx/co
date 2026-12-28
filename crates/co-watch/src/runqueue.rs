//! What GitHub's checks say of a run the machine's queue was asked for.

use std::{
    collections::BTreeMap,
    fmt,
    sync::Arc,
    thread,
};

use co_core::{
    Repo,
    RunRef,
    ScopedAnswer,
    Sha,
};
use co_github::{
    Beside as _,
    Conclusion,
    GitHub,
    GitHubError,
    JobAttempt,
    RunEvent,
    RunStatus,
};
use co_run::{
    Ci,
    Host,
    Hosted,
    HostedEnd,
    NamedTests,
    Runs,
    Whole,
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
    /// The command's words.
    pub command: &'a [String],
    /// Where the logs of the jobs are kept.
    pub runs: &'a Runs,
}

/// The logs of jobs that ended.
#[derive(Clone, Copy)]
struct Logs<'a> {
    /// Who tells one that is not kept.
    github: &'a dyn GitHub,
    /// Where they are kept; none for those that are read once.
    kept: Option<&'a Runs>,
}

/// A job's log.
struct Log {
    job: u64,
    text: String,
    /// Whether it was kept before.
    kept: bool,
}

impl Log {
    /// How the tests that `named` picks ended by all of `logs`; none where one stands in none of them.
    fn results(logs: &[Log], named: &NamedTests) -> Option<Results> {
        let texts: Vec<&str> = logs.iter().map(|log| log.text.as_str()).collect();
        JobLog(&texts.join("\n")).results(named)
    }
}

impl Logs<'_> {
    /// Those of `jobs` of `repo`, each asked beside the others. What is kept and does not read is asked again.
    fn of(&self, repo: &Repo, jobs: &[&JobAttempt]) -> Result<Vec<Log>, GitHubError> {
        let read = |github: &dyn GitHub, job: &&JobAttempt| {
            let job = job.id;
            let kept = self.kept.and_then(|runs| {
                runs.job_log(job)
                    .inspect_err(|error| tracing::warn!(%error, "co_watch::runqueue: a kept log did not read"))
                    .ok()?
            });
            if let Some(text) = kept {
                return Ok(Log {
                    job,
                    text,
                    kept: true,
                });
            }
            let text = github.job_log(repo, job)?;
            Ok(Log {
                job,
                text,
                kept: false,
            })
        };
        self.github.each_at_once(jobs, read).into_iter().collect()
    }

    /// Keeps those of `logs` that are not; one that is not written is asked for again.
    fn keep(&self, logs: &[Log]) {
        for log in logs.iter().filter(|log| !log.kept) {
            let kept = self.kept.map(|runs| runs.keep_job_log(log.job, &log.text));
            if let Some(Err(error)) = kept {
                tracing::warn!(%error, "co_watch::runqueue: a log was not kept");
            }
        }
    }
}

/// The jobs of a commit's runs for a pull request, the newest run first.
pub struct HeadJobs(Vec<(u64, Result<Jobs, Arc<GitHubError>>)>);

impl HeadJobs {
    /// Those of `commit`, each run asked beside the others.
    pub fn of(
        github: &dyn GitHub,
        repo: &Repo,
        commit: &Sha,
    ) -> Result<HeadJobs, GitHubError> {
        let runs = github.head_runs(repo, commit)?;
        let mut runs: Vec<_> = runs
            .iter()
            .filter(|run| run.event == RunEvent::PullRequest)
            .map(|run| run.id)
            .collect();
        runs.sort_unstable_by(|a, b| b.cmp(a));
        let jobs = github.each_at_once(&runs, |github, id| {
            github.job_attempts(repo, *id).map(Jobs::of)
        });
        let jobs = jobs.into_iter().map(|jobs| jobs.map_err(Arc::new));
        Ok(HeadJobs(runs.into_iter().zip(jobs).collect()))
    }
}

/// Asks GitHub for many at once.
trait AtOnce {
    /// What `ask` gives for each of `of`, in their order, each on a thread of its own.
    fn each_at_once<A: Sync, T: Send>(
        &self,
        of: &[A],
        ask: impl Fn(&dyn GitHub, &A) -> T + Sync,
    ) -> Vec<T>;
}

impl AtOnce for dyn GitHub + '_ {
    fn each_at_once<A: Sync, T: Send>(
        &self,
        of: &[A],
        ask: impl Fn(&dyn GitHub, &A) -> T + Sync,
    ) -> Vec<T> {
        let ask = &ask;
        thread::scope(|threads| {
            let asked: Vec<_> = of
                .iter()
                .map(|one| threads.beside(move || ask(self, one)))
                .collect();
            asked.into_iter().map(ScopedAnswer::joined).collect()
        })
    }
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
    /// What the logs of the jobs `tests` of `run`, which share its tests, say of those that `named` picks.
    fn listed(
        run: RunRef,
        tests: &[&JobAttempt],
        named: &NamedTests,
        logs: Logs<'_>,
    ) -> Result<Said, GitHubError> {
        if tests.iter().any(|job| job.conclusion.is_none()) {
            return Ok(Said::Going(run));
        }
        let failed: Vec<String> = tests
            .iter()
            .filter(|job| job.conclusion == Some(Conclusion::Failure))
            .map(|job| job.name.clone())
            .collect();
        let passed = |job: &&&JobAttempt| job.conclusion == Some(Conclusion::Success);
        if failed.len() + tests.iter().filter(passed).count() < tests.len() {
            return Ok(Said::Silent(run));
        }
        // A test that `named` picks may stand in the log of any of them.
        let mut read = logs.of(&run.repo, tests)?;
        let mut results = Log::results(&read, named);
        if results.is_none() && read.iter().any(|log| log.kept) {
            // GitHub may have told less of a job that had ended that moment.
            let github = logs.github;
            read = Logs { github, kept: None }.of(&run.repo, tests)?;
            results = Log::results(&read, named);
        }
        let Some(results) = results else {
            return Ok(Said::Silent(run));
        };
        logs.keep(&read);
        // What failed may be a part of the crates that the log does not list, such as the tests in their texts.
        if !failed.is_empty() && results.failed.is_empty() && named.whole_crates() {
            return Ok(Said::Red { run, jobs: failed });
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
            let completed = run.status == RunStatus::Completed;
            let attempts = github.job_attempts(repo, run.id)?;
            // Of the jobs that stand in for one another the last that had a machine ran the tests.
            let listing = hosted.jobs.iter().filter_map(|name| {
                let tries = attempts.iter().filter(|job| job.is(name));
                tries.max_by_key(|job| job.attempt)
            });
            let run = RunRef {
                repo: repo.clone(),
                id: run.id,
            };
            let listing: Vec<_> = listing.collect();
            if let Some(tests) = listing.iter().rfind(|job| job.machine) {
                let logs = Logs { github, kept: None };
                return Said::listed(run, &[tests], &named, logs);
            }
            if !listing.is_empty() {
                // Between two tries no job is under way, and GitHub does not list the next one yet.
                let over =
                    completed && listing.iter().all(|job| job.conclusion.is_some());
                return Ok(if over {
                    Said::Silent(run)
                } else {
                    Said::Going(run)
                });
            }
        }
        Ok(Said::Unseen)
    }

    /// What the jobs of `whole` say of every test, whose `commit` a branch of its own holds in `repo`.
    pub fn of_whole(
        whole: &Whole,
        (repo, commit): (&Repo, &Sha),
        command: &[String],
        github: &dyn GitHub,
    ) -> Result<Said, GitHubError> {
        let Some(every) = NamedTests::every(command) else {
            return Ok(Said::Unseen);
        };
        for run in github.head_runs(repo, commit)? {
            let jobs = Jobs::of(github.job_attempts(repo, run.id)?);
            if let Some(tests) = jobs.sharing(&whole.tests) {
                let run = RunRef {
                    repo: repo.clone(),
                    id: run.id,
                };
                let logs = Logs { github, kept: None };
                return Said::listed(run, &tests, &every, logs);
            }
        }
        Ok(Said::Unseen)
    }

    /// How a run on `host` ended by it; none while more is to come.
    pub fn ends(&self, host: Host) -> Option<HostedEnd> {
        match self {
            Said::Answered(answer) => {
                let mut says = format!("on {host}, {}", answer.ended());
                if let Some(tests) = &answer.tests {
                    says.push_str(&format!("\n{tests}"));
                }
                Some(HostedEnd {
                    passed: answer.passed(),
                    says,
                })
            }
            Said::Red { run, jobs } => Some(HostedEnd {
                passed: false,
                says: format!(
                    "on {host} no test failed by its name, but {}: {run}",
                    jobs.join(", ")
                ),
            }),
            Said::Silent(run) => Some(HostedEnd {
                passed: false,
                says: format!("on {host} the tests gave no result: {run}"),
            }),
            Said::Going(_) | Said::Unseen => None,
        }
    }
}

/// The newest try of each job of a workflow run, by its name.
struct Jobs(BTreeMap<String, JobAttempt>);

impl Jobs {
    fn of(attempts: impl IntoIterator<Item = JobAttempt>) -> Jobs {
        let mut jobs = BTreeMap::<String, JobAttempt>::new();
        for job in attempts {
            if jobs
                .get(&job.name)
                .is_none_or(|known| known.attempt < job.attempt)
            {
                jobs.insert(job.name.clone(), job);
            }
        }
        Jobs(jobs)
    }

    /// The jobs that list the tests of `name`: the one of that name, or all of `<name>, 1 of 3` and so on. None where one
    /// of them is not there.
    fn sharing(&self, name: &str) -> Option<Vec<&JobAttempt>> {
        if let Some(job) = self.0.get(name) {
            return Some(vec![job]);
        }
        let of = self.0.keys().find_map(|job| {
            let part = job.strip_prefix(name)?.strip_prefix(", 1 of ")?;
            part.parse::<usize>().ok()
        })?;
        (1..=of)
            .map(|part| self.0.get(&format!("{name}, {part} of {of}")))
            .collect()
    }
}

impl Asked<'_> {
    /// What `jobs`, those of the commit that its files are, say by its newest run.
    pub fn said(
        &self,
        jobs: &HeadJobs,
        github: &dyn GitHub,
    ) -> Result<Said, Arc<GitHubError>> {
        for (id, jobs) in &jobs.0 {
            let jobs = jobs.as_ref().map_err(Arc::clone)?;
            // A repository has other workflows, whose runs say nothing of its tests.
            if jobs.0.contains_key(&self.ci.check) || self.tests(jobs).is_some() {
                let run = RunRef {
                    repo: self.repo.clone(),
                    id: *id,
                };
                return self.of(run, jobs, github).map_err(Arc::new);
            }
        }
        Ok(Said::Unseen)
    }

    /// The jobs that list each test.
    fn tests<'j>(&self, jobs: &'j Jobs) -> Option<Vec<&'j JobAttempt>> {
        jobs.sharing(self.ci.tests.as_ref()?)
    }

    fn of(
        &self,
        run: RunRef,
        jobs: &Jobs,
        github: &dyn GitHub,
    ) -> Result<Said, GitHubError> {
        let check = jobs
            .0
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
            let kept = Some(self.runs);
            return Said::listed(run, &tests, &named, Logs { github, kept });
        }
        if check == Some(&Conclusion::Success) {
            return Ok(Said::Answered(Answer { run, tests: None }));
        }
        if check.is_none() {
            return Ok(Said::Going(run));
        }
        let red = jobs
            .0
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
