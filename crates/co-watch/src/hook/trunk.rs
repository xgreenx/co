//! The checks on the main branch of each repository `build/runs.toml` names in a `[[main]]` row. Where they turn red,
//! the member whose pull request brought a failure hears of it at once, with its team lead: each failing test or lint,
//! by the first run since the last pass that has it. One still red after the row's `repair` time is told to the lead
//! alone. Everybody told hears once that the checks pass again. A run GitHub gave no machine is told to the lead as
//! that; one that was cancelled or skipped says nothing. What was told is read from the watcher's log, so a restart
//! tells nothing twice.

use crate::hook::logged::Logged;
use crate::hook::notices::{Linked, Present, Untold};
use crate::hook::reach::Reach;
use crate::runwatch::{JobLog, MainRow};
use co_core::{PullRequestRef, Repo, Sha, StaffLimits};
use co_github::{Conclusion, Gate, GitHub, GitHubError, JobAttempt, Landed, Tested, WorkflowRun};
use co_messages::members::KeptStaff;
use co_messages::messages::record::Wake;
use co_store::roster::Directory;
use jiff::{SignedDuration, Timestamp};
use lru::LruCache;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroUsize;
use std::sync::Arc;

/// How many runs' ends are kept, so a run's jobs and logs are read once.
const ENDED: NonZeroUsize = NonZeroUsize::new(512).expect("512 is not zero");
/// The most failures, and the most other pull requests, one notice names.
const NAMED: usize = 5;

/// How long after a notice the log did not take it is tried again, without news.
const AGAIN: SignedDuration = SignedDuration::from_mins(1);

/// One workflow on a watched main branch, and the job that passes when its tests did.
struct Check<'r> {
    row: &'r MainRow,
    workflow: &'r str,
    gate: &'r str,
}

impl Check<'_> {
    /// How the notice of the red run at `url` opens, up to its colon.
    fn red(&self, url: &str) -> String {
        format!(
            "`{}` is red on {} of {}, {url}",
            self.gate, self.row.branch, self.row.repo
        )
    }

    /// How the word that it still is opens.
    fn still_red(&self, url: &str) -> String {
        format!(
            "`{}` is still red on {} of {}, {url}",
            self.gate, self.row.branch, self.row.repo
        )
    }

    /// How the word that it passes again after the red run at `url` opens.
    fn passes_again(&self, url: &str) -> String {
        format!(
            "`{}` passes again on {} of {} after {url}",
            self.gate, self.row.branch, self.row.repo
        )
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
enum End {
    Passed,
    /// What failed, by name: a test or a lint where the log names one, else the job.
    Red(BTreeSet<String>),
    /// No job got a machine of GitHub's.
    NoMachine,
    /// It was cancelled or skipped, or still goes on.
    Silent,
}

/// A red run that was told and stands, and when its team lead hears that nobody repaired it.
struct Standing {
    /// Who hears then.
    lead: String,
    /// When.
    at: Timestamp,
    /// What it says.
    text: String,
}

/// Who hears of a red run: whose pull request brought it, and the team lead of its task.
struct Hearers {
    author: String,
    lead: String,
    /// The author's name.
    name: String,
}

/// The watch of the main branches.
pub(crate) struct Trunk<G> {
    rows: Vec<MainRow>,
    github: Arc<G>,
    staff: Arc<KeptStaff>,
    limits: StaffLimits,
    reach: Arc<dyn Reach>,
    ended: LruCache<(u64, u64), End>,
    /// Each red run told since the start, by its link.
    standing: BTreeMap<String, Standing>,
}

impl<G: GitHub> Trunk<G> {
    /// The watch of `rows`, reading `github`.
    pub(crate) fn of(
        rows: Vec<MainRow>,
        github: Arc<G>,
        staff: Arc<KeptStaff>,
        limits: StaffLimits,
        reach: Arc<dyn Reach>,
    ) -> Trunk<G> {
        Trunk {
            rows,
            github,
            staff,
            limits,
            reach,
            ended: LruCache::new(ENDED),
            standing: BTreeMap::new(),
        }
    }

    /// The repositories it watches.
    pub(crate) fn repos(&self) -> BTreeSet<Repo> {
        self.rows.iter().map(|row| row.repo.clone()).collect()
    }

    /// When the next red run still standing is told to its team lead.
    pub(crate) fn next(&self) -> Option<Timestamp> {
        self.standing.values().map(|standing| standing.at).min()
    }

    /// Reads the runs on the main branch of `repo` and tells what is new, at `now`: no GitHub call where no row names it.
    pub(crate) fn moved(&mut self, log: &mut Logged, repo: &Repo, now: Timestamp) -> Result<(), Untold> {
        let rows: Vec<MainRow> = self.rows.iter().filter(|row| row.repo == *repo).cloned().collect();
        let mut untold = Ok(());
        for row in &rows {
            for (workflow, gate) in &row.workflows {
                let check = Check { row, workflow, gate };
                untold = self.follow(log, &check, now).and(untold);
            }
        }
        untold
    }

    /// Tells the team lead of each red run that still stands at `now` past its time. One the log does not take is told
    /// [`AGAIN`] later.
    pub(crate) fn overdue(&mut self, log: &mut Logged, now: Timestamp) {
        self.standing.retain(|_, standing| {
            let due = standing.at <= now;
            if due && log.once(&standing.lead, &standing.text, Wake::Now).is_ok() {
                return false;
            }
            if due {
                standing.at = now + AGAIN;
            }
            true
        });
    }

    /// Reads the runs of `check` back to the newest that passed, and tells what they say.
    fn follow(&mut self, log: &mut Logged, check: &Check<'_>, now: Timestamp) -> Result<(), Untold> {
        let Check { row, workflow, gate } = *check;
        let unread = |e: GitHubError| {
            tracing::warn!(repo = %row.repo, workflow, error = %e, "co watch.github: the main branch's checks were not read");
            Untold
        };
        let mut runs = self
            .github
            .runs(&row.repo, workflow, "push", Some(&row.branch))
            .map_err(unread)?;
        runs.sort_by_key(|run| run.id);
        let mut reds: Vec<(&WorkflowRun, BTreeSet<String>)> = Vec::new();
        let (mut unserved, mut last_pass) = (None, None);
        for (n, run) in runs.iter().enumerate().rev() {
            match self.end(&row.repo, gate, run).map_err(unread)? {
                End::Passed => {
                    self.passes_again(log, check, run, &runs[..=n])?;
                    last_pass = Some(&run.head);
                    break;
                }
                End::Red(names) => reds.push((run, names)),
                End::NoMachine if reds.is_empty() && unserved.is_none() => unserved = Some(run),
                End::NoMachine | End::Silent => {}
            }
        }
        if let Some(run) = unserved {
            self.no_machine(log, check, run)?;
        }
        reds.reverse();
        let blamed = Blamed::of(&reds).0;
        for run in &runs {
            if !blamed.iter().any(|(red, _)| red.id == run.id) {
                self.standing.remove(&run.url);
            }
        }
        for (run, names) in blamed {
            self.red(log, check, &Red { run, names, last_pass }, now)?;
        }
        Ok(())
    }

    /// How `run` ended, as its workflow's `gate` job and the others tell.
    fn end(&mut self, repo: &Repo, gate: &str, run: &WorkflowRun) -> Result<End, GitHubError> {
        let Some(conclusion) = &run.conclusion else {
            return Ok(End::Silent);
        };
        if *conclusion == Conclusion::Success {
            return Ok(End::Passed);
        }
        let attempt = (run.id, run.attempt);
        if let Some(end) = self.ended.get(&attempt) {
            return Ok(end.clone());
        }
        let jobs = self.github.job_attempts(repo, run.id)?;
        let end = match Gate(gate).tested(run.attempt, &jobs) {
            Tested::Passed => End::Passed,
            Tested::Red(_) => End::Red(self.failures(repo, &Gate(gate).failed(run.attempt, &jobs))?),
            _ if !conclusion.failed() => End::Silent,
            Tested::NoMachine => End::NoMachine,
            Tested::Open if jobs.iter().any(|job| job.machine) => End::Red(BTreeSet::from([gate.to_owned()])),
            Tested::Open if jobs.is_empty() && *conclusion == Conclusion::Cancelled => End::Silent,
            Tested::Open if jobs.is_empty() => End::Red(BTreeSet::from([run.workflow.clone()])),
            Tested::Open => End::NoMachine,
        };
        self.ended.put(attempt, end.clone());
        Ok(end)
    }

    /// The tests and lints the logs of `jobs` name as failed, and each job whose log names none or is gone.
    fn failures(&self, repo: &Repo, jobs: &[&JobAttempt]) -> Result<BTreeSet<String>, GitHubError> {
        let mut failures = BTreeSet::new();
        for job in jobs {
            let named = match self.github.job_log(repo, job.id) {
                Ok(log) => JobLog(&log).failures(),
                Err(e) if e.answered() => BTreeSet::new(),
                Err(e) => return Err(e),
            };
            if named.is_empty() {
                failures.insert(job.name.clone());
            }
            failures.extend(named);
        }
        Ok(failures)
    }

    /// Tells of `red` whose pull request brought it and the team lead, each once.
    fn red(&mut self, log: &mut Logged, check: &Check<'_>, red: &Red<'_>, now: Timestamp) -> Result<(), Untold> {
        let Red { run, names, last_pass } = red;
        if self.standing.contains_key(&run.url) {
            return Ok(());
        }
        let opening = check.red(&run.url);
        let mut landed = self
            .github
            .merged(&check.row.repo, &run.head, *last_pass)
            .map_err(|e| {
                tracing::warn!(url = %run.url, error = %e, "co watch.github: what a red run tested was not read");
                Untold
            })?;
        if last_pass.is_none() {
            landed.truncate(1);
        }
        let (own, others) = match landed.split_first() {
            Some((own, others)) => (own.pr.as_ref(), others),
            None => (None, landed.as_slice()),
        };
        let hearers = self.hearers(own)?;
        let text = format!(
            "{opening}: {}. {}{} Repair it, or tell your team lead whose it is.",
            Listed::of(names.iter().cloned()),
            match own {
                Some(pr) => format!("{pr} brought it."),
                None => format!("{} brought it, without a pull request.", run.head),
            },
            match Listed::of(others.iter().map(Landed::to_string)) {
                Listed { shown, .. } if shown.is_empty() => String::new(),
                also => format!(" Also merged since the last pass: {also}."),
            },
        );
        let told = log.told_opening(&opening)?;
        for hearer in &hearers {
            for member in BTreeSet::from([&hearer.author, &hearer.lead]) {
                if !told.contains(member) {
                    log.once(member, &text, Wake::Now)?;
                }
            }
        }
        if let Some(Hearers { lead, name, .. }) = hearers.into_iter().next() {
            let standing = Standing {
                text: format!(
                    "{}: nobody repaired it in {:#}. {name} was told.",
                    check.still_red(&run.url),
                    check.row.repair
                ),
                lead,
                at: now + check.row.repair,
            };
            self.standing.insert(run.url.clone(), standing);
        }
        Ok(())
    }

    /// Tells everybody told that one of `runs` was red that `check` passes again with `run`, the last of them, each once.
    fn passes_again(
        &self,
        log: &mut Logged,
        check: &Check<'_>,
        run: &WorkflowRun,
        runs: &[WorkflowRun],
    ) -> Result<(), Untold> {
        for red in runs {
            let opening = check.passes_again(&red.url);
            let heard = log.told_opening(&opening)?;
            for member in log.told_opening(&check.red(&red.url))?.difference(&heard) {
                log.once(member, &format!("{opening}: {}", run.url), Wake::Ride)?;
            }
        }
        Ok(())
    }

    /// Tells the team lead of the pull request `run` tested that GitHub gave it no machine, once.
    fn no_machine(&self, log: &mut Logged, check: &Check<'_>, run: &WorkflowRun) -> Result<(), Untold> {
        let Check { row, gate, .. } = *check;
        let text = format!(
            "`{gate}` on {} of {} got no machine from GitHub: {}. No test failed.",
            row.branch, row.repo, run.url
        );
        if log.opened(&text)? {
            return Ok(());
        }
        let landed = self.github.merged(&row.repo, &run.head, None).map_err(|e| {
            tracing::warn!(url = %run.url, error = %e, "co watch.github: what a run without a machine tested was not read");
            Untold
        })?;
        for hearer in self.hearers(landed.first().and_then(|own| own.pr.as_ref()))? {
            log.once(&hearer.lead, &text, Wake::Ride)?;
        }
        Ok(())
    }

    /// Who hears of a red run `pr` brought: by its task, open or closed since; the managers where no task links it.
    fn hearers(&self, pr: Option<&PullRequestRef>) -> Result<Vec<Hearers>, Untold> {
        let reached = self.reach.look();
        let url = pr.map(PullRequestRef::to_string);
        let read = self.staff.read(|index, roster| {
            let present = Present {
                roster,
                limits: &self.limits,
                reached: &*reached,
            };
            let linked = url.as_deref().and_then(|url| {
                Linked::find(index.open(), url)
                    .or_else(|| Linked::find(index.tasks(), url))
                    .and_then(|(task, by)| Some((Linked::of(task, by, &present)?, Linked::lead(task, &present)?)))
            });
            let Some((author, lead)) = linked else {
                let managers = present.managers().into_iter();
                return managers
                    .map(|manager| Hearers {
                        author: manager.clone(),
                        lead: manager,
                        name: "The manager".to_owned(),
                    })
                    .collect();
            };
            let directory = Directory::of(index.tasks(), roster);
            vec![Hearers {
                name: directory.label(&author.to).to_owned(),
                author: author.to,
                lead: lead.to,
            }]
        });
        read.map_err(|e| {
            tracing::warn!(error = %e, "co watch.github: who hears of the main branch was not read");
            Untold
        })
    }
}

/// A red run that brought failures, what they are, and the commit of the last run before it that passed.
struct Red<'r> {
    run: &'r WorkflowRun,
    names: BTreeSet<String>,
    last_pass: Option<&'r Sha>,
}

/// What still fails in the newest of a branch's red runs, by the run that brought each failure: the first of those that
/// have it without a break up to the newest.
struct Blamed<'r>(Vec<(&'r WorkflowRun, BTreeSet<String>)>);

impl<'r> Blamed<'r> {
    /// Of `reds`, the runs since the last pass, oldest first.
    fn of(reds: &[(&'r WorkflowRun, BTreeSet<String>)]) -> Blamed<'r> {
        let Some((_, mut left)) = reds.last().cloned() else {
            return Blamed(Vec::new());
        };
        let mut blamed = Vec::new();
        let earlier = reds.iter().rev().skip(1).map(|(_, names)| Some(names)).chain([None]);
        for ((run, _), before) in reds.iter().rev().zip(earlier) {
            let brought: BTreeSet<String> = left
                .iter()
                .filter(|name| before.is_none_or(|before| !before.contains(*name)))
                .cloned()
                .collect();
            left.retain(|name| !brought.contains(name));
            if !brought.is_empty() {
                blamed.push((*run, brought));
            }
        }
        Blamed(blamed)
    }
}

/// The first [`NAMED`] of a list, and how many more it has.
struct Listed {
    shown: Vec<String>,
    more: usize,
}

impl Listed {
    fn of(all: impl Iterator<Item = String>) -> Listed {
        let mut shown: Vec<String> = all.collect();
        let more = shown.len().saturating_sub(NAMED);
        shown.truncate(NAMED);
        Listed { shown, more }
    }
}

impl fmt::Display for Listed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.shown.join(", "))?;
        match self.more {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}
