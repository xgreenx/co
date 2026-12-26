//! What a workflow run says of the files it tested, read from its jobs.

use std::cmp::Reverse;

use co_core::Conclusion;

use super::actions::{
    JobAttempt,
    WorkflowRun,
};

/// What is said of a run whose tests got no machine.
pub const NO_MACHINE: &str = "no machine came, nothing was tested";

/// A workflow's job that passes when its tests did, by name. The run's own conclusion does not tell: GitHub ends a run
/// as failed or cancelled once one job got no machine, though another try at that job passed.
#[derive(Debug, Clone, Copy)]
pub struct Gate<'a>(pub &'a str);

/// What a run's jobs say of the files they tested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tested {
    /// The [`Gate`] passed in the newest attempt, and no job is red.
    Passed,
    /// This job failed, or its time limit cut it off as a hanging test is: one of the newest attempt, or of an older one
    /// where the gate has not passed since.
    Red(String),
    /// No job of the newest attempt got a machine, and GitHub gave one up.
    NoMachine,
    /// None of these: a job waits or runs, or the run was cancelled, before any job started or while they ran.
    Open,
}

/// How a run ended for the files it tested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// Its tests passed.
    Passed,
    /// Jobs of it failed on their files.
    Red {
        /// Those, the [`Gate`] aside.
        failed: Vec<JobAttempt>,
        /// The other jobs of its newest attempt that neither passed nor were skipped, the [`Gate`] aside.
        unsaid: Vec<JobAttempt>,
    },
    /// It failed, and no job but the [`Gate`] says on what: the gate by name, or the workflow where no job started.
    Broken(String),
    /// No job got a machine of GitHub's.
    NoMachine,
    /// It was cancelled or skipped, or still goes on.
    Silent,
}

impl Ended {
    /// The job that is red, or none where it passed; nothing where it says nothing of its files. A job that is `spared`
    /// makes no run red, and one that says nothing beside it hides no older run.
    pub fn red(self, spared: impl Fn(&str) -> bool) -> Option<Option<String>> {
        match self {
            Ended::Passed => Some(None),
            Ended::Broken(name) => Some(Some(name)),
            Ended::Red { failed, unsaid } => {
                match failed.into_iter().find(|job| !spared(&job.name)) {
                    Some(job) => Some(Some(job.name)),
                    None if unsaid.iter().all(|job| spared(&job.name)) => Some(None),
                    None => None,
                }
            }
            Ended::NoMachine | Ended::Silent => None,
        }
    }
}

impl Gate<'_> {
    /// How `run` ended. `jobs` reads its jobs at every attempt, and is asked only where its conclusion does not tell.
    pub fn ended<E>(
        self,
        run: &WorkflowRun,
        jobs: impl FnOnce() -> Result<Vec<JobAttempt>, E>,
    ) -> Result<Ended, E> {
        let Some(conclusion) = &run.conclusion else {
            return Ok(Ended::Silent);
        };
        if *conclusion == Conclusion::Success {
            return Ok(Ended::Passed);
        }
        let jobs = jobs()?;
        Ok(match self.tested(run.attempt, &jobs) {
            Tested::Passed => Ended::Passed,
            Tested::Red(_) => {
                let failed: Vec<JobAttempt> = self
                    .failed(run.attempt, &jobs)
                    .into_iter()
                    .cloned()
                    .collect();
                let unsaid = jobs.into_iter().filter(|job| {
                    job.attempt == run.attempt
                        && job.name != self.0
                        && !matches!(
                            job.conclusion,
                            Some(Conclusion::Success | Conclusion::Skipped)
                        )
                        && !failed.iter().any(|red| red.name == job.name)
                });
                Ended::Red {
                    unsaid: unsaid.collect(),
                    failed,
                }
            }
            _ if !conclusion.failed() => Ended::Silent,
            Tested::Open if self.stopped(run.attempt, &jobs) => Ended::Silent,
            Tested::NoMachine => Ended::NoMachine,
            Tested::Open if jobs.iter().any(|job| job.machine) => {
                Ended::Broken(self.0.to_owned())
            }
            Tested::Open if jobs.is_empty() && *conclusion == Conclusion::Cancelled => {
                Ended::Silent
            }
            Tested::Open if jobs.is_empty() => Ended::Broken(run.workflow.clone()),
            Tested::Open => Ended::NoMachine,
        })
    }

    /// The newest of `runs` whose end `tells` something, with that. `jobs` reads the jobs of a run by its number.
    pub fn newest<T, E>(
        self,
        mut runs: Vec<WorkflowRun>,
        jobs: impl Fn(u64) -> Result<Vec<JobAttempt>, E>,
        tells: impl Fn(Ended) -> Option<T>,
    ) -> Result<Option<(WorkflowRun, T)>, E> {
        runs.sort_by_key(|run| Reverse(run.id));
        for run in runs {
            if let Some(told) = tells(self.ended(&run, || jobs(run.id))?) {
                return Ok(Some((run, told)));
            }
        }
        Ok(None)
    }

    /// Whether a job of `attempt` was cancelled on its machine, by a person or for a newer run.
    fn stopped(self, attempt: u64, jobs: &[JobAttempt]) -> bool {
        let mut newest = jobs
            .iter()
            .filter(|job| job.attempt == attempt && job.name != self.0);
        newest.any(|job| job.machine && job.conclusion == Some(Conclusion::Cancelled))
    }

    /// What the `jobs` of a run at its newest `attempt` say, those of its older attempts included.
    pub fn tested(self, attempt: u64, jobs: &[JobAttempt]) -> Tested {
        let newest = || jobs.iter().filter(|job| job.attempt == attempt);
        if let Some(red) = self.reds(newest).next() {
            return Tested::Red(red.name.clone());
        }
        if newest()
            .any(|job| job.name == self.0 && job.conclusion == Some(Conclusion::Success))
        {
            return Tested::Passed;
        }
        if let Some(red) = self.reds(|| jobs.iter()).next() {
            return Tested::Red(red.name.clone());
        }
        let tests = || newest().filter(|job| job.name != self.0);
        let given_up = tests().any(|job| job.conclusion == Some(Conclusion::Cancelled));
        if given_up && tests().all(|job| !job.machine && job.conclusion.is_some()) {
            return Tested::NoMachine;
        }
        Tested::Open
    }

    /// The jobs of a run at its newest `attempt` that make it [`Tested::Red`]; none of one that is not.
    pub fn failed(self, attempt: u64, jobs: &[JobAttempt]) -> Vec<&JobAttempt> {
        match self.tested(attempt, jobs) {
            Tested::Red(_) => {
                let newest: Vec<&JobAttempt> = self
                    .reds(|| jobs.iter().filter(|job| job.attempt == attempt))
                    .collect();
                if newest.is_empty() {
                    self.reds(|| jobs.iter()).collect()
                } else {
                    newest
                }
            }
            Tested::Passed | Tested::NoMachine | Tested::Open => Vec::new(),
        }
    }

    /// The jobs that failed: each whose last ended attempt on a machine neither passed nor was skipped. An attempt that
    /// got no machine or was cancelled says nothing about the files.
    fn reds<'j, I: Iterator<Item = &'j JobAttempt>>(
        self,
        jobs: impl Fn() -> I,
    ) -> impl Iterator<Item = &'j JobAttempt> {
        let ended = move || {
            let ran = jobs().filter(move |job| job.machine && job.name != self.0);
            let ran = ran.filter_map(|job| Some((job, job.conclusion.as_ref()?)));
            ran.filter(|(_, how)| **how != Conclusion::Cancelled)
        };
        let later = move |job: &JobAttempt, (other, _): (&JobAttempt, &Conclusion)| {
            other.name == job.name && other.attempt > job.attempt
        };
        ended()
            .filter(|(_, how)| !matches!(how, Conclusion::Success | Conclusion::Skipped))
            .filter(move |(job, _)| !ended().any(|other| later(job, other)))
            .map(|(job, _)| job)
    }
}
