//! The checks on the main branch of each repository `build/runs.toml` names in a `[[main]]` row. Where they turn red,
//! the member whose pull request brought a failure hears of it at once, with its team lead: each failing test or lint,
//! by the first run since the last pass that has it. A test that was red in an earlier run too, with a pass between, is
//! likely flaky: the team lead alone hears of it, as of a red run by the clock with several merges since the last pass, of
//! which any can have brought it. A run still red after the row's `repair` time is told to the lead
//! alone. Everybody told hears once that the checks pass again. A run GitHub gave no machine is told to the lead as
//! that; one that was cancelled or skipped says nothing. What was told is read from the watcher's log, so a restart
//! tells nothing twice.

use crate::{
    hook::{
        linked::{
            Linked,
            Present,
        },
        logged::{
            Logged,
            Untold,
        },
        reach::Reach,
    },
    listed::FirstFew,
    mainnames::MainNames,
    runwatch::{
        Failure,
        JobLog,
    },
    watched::WatchedRows,
};
use co_core::{
    Live,
    MANAGER,
    PullRequestRef,
    Repo,
    Sha,
    TEAM_LEAD,
    Whole as _,
};
use co_github::{
    Conclusion,
    Ended,
    Gate,
    GitHub,
    GitHubError,
    JobAttempt,
    Landed,
    MainRow,
    RunEvent,
    WorkflowRun,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use co_store::{
    called::called,
    roster::Directory,
    settings::Settings,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use lru::LruCache;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    num::NonZeroUsize,
    sync::{
        Arc,
        Mutex,
    },
};

/// How many runs' ends are kept, so a run's jobs and logs are read once.
const ENDED: NonZeroUsize = NonZeroUsize::new(512).expect("512 is not zero");
/// The most failures, and the most other pull requests, one notice names.
const NAMED: usize = 5;

/// How long after a notice the log did not take it is tried again, without news.
const AGAIN: SignedDuration = SignedDuration::from_mins(1);

/// One workflow on a watched main branch, and the job that passes when its tests did.
struct Check<'r> {
    row: &'r MainRow,
    /// The repository's default branch.
    branch: &'r str,
    workflow: &'r str,
    gate: &'r str,
}

impl Check<'_> {
    /// How the notice of the red run at `url` opens, up to its colon.
    fn red(&self, url: &str) -> String {
        format!(
            "`{}` is red on {} of {}, {url}",
            self.gate, self.branch, self.row.repo
        )
    }

    /// How the word that it still is opens.
    fn still_red(&self, url: &str) -> String {
        format!(
            "`{}` is still red on {} of {}, {url}",
            self.gate, self.branch, self.row.repo
        )
    }

    /// How the word that it passes again after the red run at `url` opens.
    fn passes_again(&self, url: &str) -> String {
        format!(
            "`{}` passes again on {} of {} after {url}",
            self.gate, self.branch, self.row.repo
        )
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
enum End {
    Passed,
    /// What failed, by name: a test or a lint where the log names one, else the job.
    Red(BTreeSet<Failure>),
    /// No job got a machine of GitHub's.
    NoMachine,
    /// It was cancelled or skipped, or still goes on.
    Silent,
}

/// A red run that was told and stands, and when its team lead hears that nobody repaired it.
struct Standing {
    repo: Repo,
    workflow: String,
    /// Who hears then.
    lead: String,
    /// When.
    at: Timestamp,
    /// What it says.
    text: String,
}

impl Standing {
    /// Whether one of `rows` has its workflow watched.
    fn is_watched(&self, rows: &[MainRow]) -> bool {
        let here = |row: &MainRow| row.repo == self.repo;
        rows.iter()
            .any(|row| here(row) && row.workflows.contains_key(&self.workflow))
    }
}

/// Who hears of a red run: whose pull request brought it, and the team lead of its task.
struct Hearers {
    author: String,
    lead: String,
    /// The author's name.
    name: String,
}

/// The default branch of each repository whose checks are watched, as last read.
#[derive(Clone, Default)]
pub(crate) struct Watched(Arc<Mutex<BTreeMap<Repo, String>>>);

impl Watched {
    /// Whether `branch` is that of `repo`.
    pub(crate) fn holds(&self, repo: &Repo, branch: &str) -> bool {
        let read = self.0.lock().whole();
        read.get(repo).is_some_and(|main| main == branch)
    }

    fn keep(&self, repo: &Repo, branch: &str) {
        let mut read = self.0.lock().whole();
        read.insert(repo.clone(), branch.to_owned());
    }
}

/// The watch of the main branches.
pub(crate) struct Trunk<G> {
    rows: Live<WatchedRows>,
    /// The checks that were read since a row named them: each repository, workflow and gate.
    begun: BTreeSet<(Repo, String, String)>,
    names: MainNames,
    watched: Watched,
    github: Arc<G>,
    staff: Arc<KeptStaff>,
    settings: Settings,
    reach: Arc<dyn Reach>,
    ended: LruCache<(u64, u64), End>,
    /// Each red run told since the start, by its link.
    standing: BTreeMap<String, Standing>,
}

impl<G: GitHub> Trunk<G> {
    /// The watch of the main branches that `rows` name at each look, reading `github`.
    pub(crate) fn of(
        rows: Live<WatchedRows>,
        github: Arc<G>,
        staff: Arc<KeptStaff>,
        settings: Settings,
        reach: Arc<dyn Reach>,
    ) -> Trunk<G> {
        Trunk {
            rows,
            begun: BTreeSet::new(),
            names: MainNames::default(),
            watched: Watched::default(),
            github,
            staff,
            settings,
            reach,
            ended: LruCache::new(ENDED),
            standing: BTreeMap::new(),
        }
    }

    /// The branches that it watches.
    pub(crate) fn watched(&self) -> Watched {
        self.watched.clone()
    }

    /// The repositories of which rows name a check since the last call: it is to be read without an event.
    pub(crate) fn begins(&mut self) -> BTreeSet<Repo> {
        let rows = self.rows.now();
        let named = rows.mains.iter().flat_map(|row| {
            let of = |(workflow, gate): (&String, &String)| {
                (row.repo.clone(), workflow.clone(), gate.clone())
            };
            row.workflows.iter().map(of)
        });
        let named: BTreeSet<_> = named.collect();
        let new = named
            .difference(&self.begun)
            .map(|(repo, ..)| repo.clone())
            .collect();
        self.begun = named;
        new
    }

    /// When the next red run still standing is told to its team lead.
    pub(crate) fn next(&self) -> Option<Timestamp> {
        self.standing.values().map(|standing| standing.at).min()
    }

    /// Reads the runs on the main branch of `repo` and tells what is new, at `now`: no GitHub call where no row names it.
    pub(crate) fn moved(
        &mut self,
        log: &mut Logged,
        repo: &Repo,
        now: Timestamp,
    ) -> Result<(), Untold> {
        let rows = self.rows.now();
        let mut rows = rows.mains.iter().filter(|row| row.repo == *repo).peekable();
        if rows.peek().is_none() {
            return Ok(());
        }
        let branch = self.names.of(repo, &*self.github, now).map_err(|e| {
            tracing::warn!(%repo, error = %e, "co watch.github: the default branch was not read");
            Untold
        })?;
        self.watched.keep(repo, &branch);
        let mut untold = Ok(());
        for row in rows {
            for (workflow, gate) in &row.workflows {
                let check = Check {
                    row,
                    branch: &branch,
                    workflow,
                    gate,
                };
                untold = self.follow(log, &check, now).and(untold);
            }
        }
        untold
    }

    /// Tells the team lead of each red run that still stands at `now` past its time. One the log does not take is told
    /// [`AGAIN`] later, and one that no row has watched any more is forgotten.
    pub(crate) fn overdue(&mut self, log: &mut Logged, now: Timestamp) {
        let rows = self.rows.now();
        self.standing.retain(|_, standing| {
            if !standing.is_watched(&rows.mains) {
                return false;
            }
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
    fn follow(
        &mut self,
        log: &mut Logged,
        check: &Check<'_>,
        now: Timestamp,
    ) -> Result<(), Untold> {
        let Check {
            row,
            branch,
            workflow,
            gate,
        } = *check;
        let unread = |e: GitHubError| {
            tracing::warn!(repo = %row.repo, workflow, error = %e, "co watch.github: the main branch's checks were not read");
            Untold
        };
        let mut runs = self
            .github
            .main_runs(&row.repo, workflow, branch)
            .map_err(unread)?;
        runs.reverse();
        let mut reds: Vec<(&WorkflowRun, BTreeSet<Failure>)> = Vec::new();
        let (mut unserved, mut last_pass, mut before) = (None, None, &runs[..0]);
        for (n, run) in runs.iter().enumerate().rev() {
            match self.end(&row.repo, gate, run).map_err(unread)? {
                End::Passed => {
                    self.passes_again(log, check, run, &runs[..=n])?;
                    (last_pass, before) = (Some(&run.head), &runs[..n]);
                    break;
                }
                End::Red(names) => reds.push((run, names)),
                End::NoMachine if reds.is_empty() && unserved.is_none() => {
                    unserved = Some(run)
                }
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
            let seen = self.seen(check, before, &names).map_err(unread)?;
            let red = Red {
                run,
                names,
                seen,
                last_pass,
            };
            self.red(log, check, &red, now)?;
        }
        Ok(())
    }

    /// Which tests of `names` were red in one of `before` too, the runs up to the last that passed, each with the newest
    /// that has it. A file's name is left out: another of its tests may have failed there.
    fn seen<'r>(
        &mut self,
        check: &Check<'_>,
        before: &'r [WorkflowRun],
        names: &BTreeSet<Failure>,
    ) -> Result<BTreeMap<Failure, &'r WorkflowRun>, GitHubError> {
        let mut unseen: BTreeSet<&Failure> =
            names.iter().filter(|name| name.is_one_test()).collect();
        let mut seen = BTreeMap::new();
        for run in before.iter().rev() {
            if unseen.is_empty() {
                break;
            }
            if let End::Red(earlier) = self.end(&check.row.repo, check.gate, run)? {
                seen.extend(
                    unseen
                        .extract_if(.., |name| earlier.contains(*name))
                        .map(|name| (name.clone(), run)),
                );
            }
        }
        Ok(seen)
    }

    /// How `run` ended, as its workflow's `gate` job and the others tell.
    fn end(
        &mut self,
        repo: &Repo,
        gate: &str,
        run: &WorkflowRun,
    ) -> Result<End, GitHubError> {
        let attempt = (run.id, run.attempt);
        if let Some(end) = self.ended.get(&attempt) {
            return Ok(end.clone());
        }
        let end =
            match Gate(gate).ended(run, || self.github.job_attempts(repo, run.id))? {
                Ended::Passed => End::Passed,
                Ended::Red { failed, .. } => End::Red(self.failures(repo, &failed)?),
                Ended::Broken(name) => End::Red(BTreeSet::from([Failure::Check(name)])),
                Ended::NoMachine => End::NoMachine,
                Ended::Silent => End::Silent,
            };
        // Of these no job was read; a run that goes on ends in the same attempt.
        if !matches!(run.conclusion, None | Some(Conclusion::Success)) {
            self.ended.put(attempt, end.clone());
        }
        Ok(end)
    }

    /// The tests and lints the logs of `jobs` name as failed, and each job whose log names none or is gone.
    fn failures(
        &self,
        repo: &Repo,
        jobs: &[JobAttempt],
    ) -> Result<BTreeSet<Failure>, GitHubError> {
        let rows = self.rows.now();
        let mut failures = BTreeSet::new();
        for job in jobs {
            let named = match self.github.job_log(repo, job.id) {
                Ok(log) => JobLog(&log).failures(&rows.runners),
                Err(e) if e.answered() => BTreeSet::new(),
                Err(e) => return Err(e),
            };
            if named.is_empty() {
                failures.insert(Failure::Check(job.name.clone()));
            }
            failures.extend(named);
        }
        Ok(failures)
    }

    /// Tells of `red` whose pull request brought it and the team lead, each once; the lead alone where every failure is
    /// likely flaky.
    fn red(
        &mut self,
        log: &mut Logged,
        check: &Check<'_>,
        red: &Red<'_>,
        now: Timestamp,
    ) -> Result<(), Untold> {
        let Red { run, last_pass, .. } = red;
        if self.standing.contains_key(&run.url) {
            return Ok(());
        }
        let mut landed = self
            .github
            .merged(&check.row.repo, run.head.as_str(), *last_pass)
            .map_err(|e| {
                tracing::warn!(url = %run.url, error = %e, "co watch.github: what a red run tested was not read");
                Untold
            })?;
        if last_pass.is_none() {
            landed.truncate(1);
        }
        let hearers = self.hearers(landed.first().and_then(|own| own.pr.as_ref()))?;
        let opening = check.red(&run.url);
        let back = check.row.back.as_deref();
        let text = format!("{opening}: {}", red.told(check.branch, &landed, back));
        let told = log.told_opening(&opening)?;
        let by = red.brought_by(&landed);
        for Hearers { author, lead, .. } in &hearers {
            let asked = (by == By::Newest).then_some(author);
            for member in asked.into_iter().chain([lead]).collect::<BTreeSet<_>>() {
                if !told.contains(member) {
                    log.once(member, &text, Wake::Now)?;
                }
            }
        }
        if let Some(Hearers { lead, name, .. }) = hearers.into_iter().next() {
            let who = match by {
                By::Newest => format!("{name} was told."),
                By::OneOf => "Which merge brought it is not known.".to_owned(),
                By::NoMerge => "No merge brought it.".to_owned(),
                By::Flaky => "It was taken for flaky.".to_owned(),
            };
            let standing = Standing {
                repo: check.row.repo.clone(),
                workflow: check.workflow.to_owned(),
                text: format!(
                    "{}: nobody repaired it in {:#}. {who}",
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

    /// Tells everybody told that one of `runs` was red that `check` passes again with `run`, the last of them, each once. Who left
    /// the staff since is passed over, so that the others and the newer red runs are told.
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
                let text = format!("{opening}: {}", run.url);
                if log.reaches(member, &text)? {
                    log.once(member, &text, Wake::Ride)?;
                }
            }
        }
        Ok(())
    }

    /// Tells the team lead of the pull request `run` tested that GitHub gave it no machine, once.
    fn no_machine(
        &self,
        log: &mut Logged,
        check: &Check<'_>,
        run: &WorkflowRun,
    ) -> Result<(), Untold> {
        let Check {
            row, branch, gate, ..
        } = *check;
        let text = format!(
            "`{gate}` on {branch} of {} got no machine from GitHub: {}. No test failed.",
            row.repo, run.url
        );
        if log.opened(&text)? {
            return Ok(());
        }
        let landed = self.github.merged(&row.repo, run.head.as_str(), None).map_err(|e| {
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
        let set = self.settings.now();
        let read = self.staff.read(|index, roster| {
            let present = Present {
                roster,
                limits: &set.limits,
                reached: &*reached,
            };
            let linked = pr.and_then(|pr| {
                Linked::find(index.open(), pr)
                    .or_else(|| Linked::find(index.tasks(), pr))
                    .and_then(|(task, by)| {
                        Some((
                            Linked::of(task, by, &present)?,
                            Linked::lead(task, &present)?,
                        ))
                    })
            });
            let Some((author, lead)) = linked else {
                let managers = present.managers().into_iter();
                return managers
                    .map(|manager| Hearers {
                        author: manager.clone(),
                        lead: manager,
                        name: format!("The {}", called(MANAGER)),
                    })
                    .collect();
            };
            let directory = Directory::of(index.tasks(), roster);
            vec![Hearers {
                name: called(directory.label(&author.to)).to_string(),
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

/// A red run that brought failures, what they are, which of them an earlier run had, and the commit of the last run
/// before it that passed.
struct Red<'r> {
    run: &'r WorkflowRun,
    names: BTreeSet<Failure>,
    seen: BTreeMap<Failure, &'r WorkflowRun>,
    last_pass: Option<&'r Sha>,
}

/// What brought the failures of a red run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// The newest merge that it tested: each has a run of its own, or it is the only one since the last pass.
    Newest,
    /// One of several that came since the run before it by the clock.
    OneOf,
    /// None: the branch passed at the same commit.
    NoMerge,
    /// An earlier run had every one of them.
    Flaky,
}

impl Red<'_> {
    /// What brought its failures, where `landed` came to the branch since the last pass.
    fn brought_by(&self, landed: &[Landed]) -> By {
        let scheduled = self.run.event == RunEvent::Schedule;
        match landed {
            _ if self.brought().next().is_none() => By::Flaky,
            [] if self.last_pass == Some(&self.run.head) => By::NoMerge,
            [_] if scheduled && self.last_pass.is_none() => By::OneOf,
            [_, _, ..] if scheduled => By::OneOf,
            _ => By::Newest,
        }
    }

    /// The failures no earlier run had.
    fn brought(&self) -> impl Iterator<Item = &Failure> {
        self.names
            .iter()
            .filter(|name| !self.seen.contains_key(*name))
    }

    /// What its notice says after the opening, where `landed` came to `branch` since the last pass, its own change first.
    fn told(&self, branch: &str, landed: &[Landed], back: Option<&str>) -> String {
        let flaky = FirstFew::<NAMED>::of(
            self.seen
                .iter()
                .map(|(name, run)| format!("{name} (red in {} too)", run.url)),
        );
        let own = landed
            .first()
            .map_or_else(|| self.run.head.to_string(), Landed::to_string);
        let brought = FirstFew::<NAMED>::of(self.brought().map(Failure::to_string));
        let by = self.brought_by(landed);
        if by == By::Flaky {
            return format!(
                "{flaky}. {branch} passed between, so likely flaky. {own} is not blamed."
            );
        }
        let without = match landed.first() {
            Some(Landed { pr: Some(_), .. }) => "",
            _ => ", without a pull request",
        };
        let mut named = BTreeSet::from([own.clone()]);
        let also = FirstFew::<NAMED>::of(
            landed
                .iter()
                .map(Landed::to_string)
                .filter(|one| named.insert(one.clone())),
        );
        let mut told = match by {
            By::NoMerge => format!(
                "{brought}. Nothing was merged since the last pass, at the same commit {own}."
            ),
            By::OneOf => format!(
                "{brought}. It is not known which merge brought it: a schedule started the run. The newest is {own}."
            ),
            By::Newest | By::Flaky => format!("{brought}. {own} brought it{without}."),
        };
        if !also.shown.is_empty() {
            told += &format!(" Also merged since the last pass: {also}.");
        }
        if !flaky.shown.is_empty() {
            told += &format!(" Likely flaky, for {branch} passed between: {flaky}.");
        }
        told += &format!(
            " Repair it, or tell your {:#} whose it is.",
            called(TEAM_LEAD)
        );
        if let Some(back) = back {
            told += &format!(" {back}");
        }
        told
    }
}

/// What still fails in the newest of a branch's red runs, by the run that brought each failure: the first of those that
/// have it without a break up to the newest.
struct Blamed<'r>(Vec<(&'r WorkflowRun, BTreeSet<Failure>)>);

impl<'r> Blamed<'r> {
    /// Of `reds`, the runs since the last pass, oldest first.
    fn of(reds: &[(&'r WorkflowRun, BTreeSet<Failure>)]) -> Blamed<'r> {
        let Some((_, mut left)) = reds.last().cloned() else {
            return Blamed(Vec::new());
        };
        let mut blamed = Vec::new();
        let earlier = reds
            .iter()
            .rev()
            .skip(1)
            .map(|(_, names)| Some(names))
            .chain([None]);
        for ((run, _), before) in reds.iter().rev().zip(earlier) {
            let brought: BTreeSet<Failure> = left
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
