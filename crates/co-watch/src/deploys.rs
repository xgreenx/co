//! The deployments of the workflows `build/deploys.toml` names: once a run of one ends, the log of each task it belongs
//! to gets one line that says how, and until then the page reads its steps. A run started by a member's command belongs
//! to the task of the member's rows, any other to the tasks that link the pull request its commit came with; a run that
//! belongs to none is written nowhere.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    io,
    mem,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Build,
    Conclusion,
    ConfigError,
    Deployed,
    MemberName,
    Refusal,
    Repo,
    RunRef,
    Sha,
    TEAM_LEAD,
    Whole as _,
};
use co_github::{
    GitHub,
    GitHubError,
    NoCarry,
    WorkflowRun,
};
use co_messages::{
    members::KeptStaff,
    msg::prompt::Starts,
    underway::{
        Running,
        Step,
        Underway,
        Usual,
    },
};
use co_store::{
    roster::Session,
    settings::Settings,
    store::{
        Store,
        Writer,
    },
    task::{
        LoadError,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    duty::{
        Duty,
        News,
        Tell,
        news::{
            Bell,
            BellNews,
        },
    },
    event::GitHubEvent,
    hook::Kind,
    prs::Hears,
    safeguards::Staffed,
    tried::{
        Tried,
        Tries,
    },
};

/// The table in the build folder.
const FILE: &str = "deploys.toml";
/// How long after a pass the next one looks, for a run whose event was lost.
const EVERY: Duration = Duration::from_secs(900);
/// How long while a step may start unseen: GitHub tells of a job once it is queued and once it ends, never as it starts.
const STEPS: Duration = Duration::from_secs(60);
/// How long it is kept who started a run: GitHub ends one that waits for an approval after 30 days.
const KEPT: SignedDuration = SignedDuration::from_hours(31 * 24);

/// A row of `build/deploys.toml`: a workflow whose runs deploy something.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeployRow {
    /// Its repository.
    pub repo: Repo,
    /// Its file's name.
    pub workflow: String,
    /// What its runs deploy, in the owner's words.
    pub name: String,
    /// The events whose runs deploy, such as `push`. A run of any other, such as a pull request's check, is no
    /// deployment.
    pub events: Vec<String>,
}

/// `build/deploys.toml`: its rows.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeploysFile {
    #[serde(default)]
    deploy: Vec<DeployRow>,
}

impl DeployRow {
    /// The rows of `deploys.toml` in `build`; none where there is no such file.
    pub fn all(build: &Build) -> Result<Vec<DeployRow>, ConfigError> {
        let file = build.read_if_there::<DeploysFile>(FILE)?;
        Ok(file.map(|file| file.deploy).unwrap_or_default())
    }

    /// The key of its runs that `event` started in the duty's record.
    fn key(&self, event: &str) -> String {
        format!("{}/{} {event}", self.repo, self.workflow)
    }

    /// How a message names the runs it follows, whatever its file is called.
    fn runs(&self, event: &str) -> String {
        format!("the {event} deployments of {} in {}", self.name, self.repo)
    }

    /// Its run `id`.
    fn run(&self, id: u64) -> RunRef {
        RunRef {
            repo: self.repo.clone(),
            id,
        }
    }
}

/// What tells the duty of a run between its looks: GitHub's event of one or of a job of one that goes on, and a member's
/// command that started one.
pub struct RunNews {
    workflows: BTreeMap<Repo, BTreeSet<String>>,
    underway: Arc<Underway>,
    started: Arc<Mutex<BTreeMap<RunRef, MemberName>>>,
    bell: Bell,
}

/// What [`RunNews`] heard and the duty has not taken yet.
#[derive(Clone)]
pub struct Heard {
    started: Arc<Mutex<BTreeMap<RunRef, MemberName>>>,
    rung: BellNews,
}

impl RunNews {
    /// What hears of the runs of the workflows `rows` name and of the jobs of those `underway`, and what the duty
    /// takes from it.
    pub fn of(rows: &[DeployRow], underway: Arc<Underway>) -> (RunNews, Heard) {
        let started = Arc::new(Mutex::default());
        let (bell, rung) = Bell::hung();
        let mut workflows: BTreeMap<Repo, BTreeSet<String>> = BTreeMap::new();
        for row in rows {
            workflows
                .entry(row.repo.clone())
                .or_default()
                .insert(row.workflow.clone());
        }
        let news = RunNews {
            workflows,
            underway,
            started: Arc::clone(&started),
            bell,
        };
        let heard = Heard { started, rung };
        (news, heard)
    }
}

impl Hears for RunNews {
    fn hear(&self, event: &GitHubEvent) {
        let ours = match event.kind {
            // One that does not name its workflow may be of ours.
            Kind::WorkflowRun => self.workflows.get(&event.repo).is_some_and(|ours| {
                let named = event.workflow.as_ref();
                named.is_none_or(|workflow| ours.contains(workflow))
            }),
            // Each job is a check run of its run's commit.
            Kind::CheckRun => event
                .head
                .as_ref()
                .is_some_and(|head| self.underway.runs_on(&event.repo, head)),
            _ => false,
        };
        if ours {
            self.bell.ring();
        }
    }
}

impl Starts for RunNews {
    fn started(&self, member: &MemberName, runs: &BTreeSet<RunRef>) {
        let ours: Vec<&RunRef> = runs
            .iter()
            .filter(|run| self.workflows.contains_key(&run.repo))
            .collect();
        if ours.is_empty() {
            return;
        }
        let mut started = self.started.lock().whole();
        for run in ours {
            started.entry(run.clone()).or_insert_with(|| member.clone());
        }
        drop(started);
        self.bell.ring();
    }
}

/// The deployments duty over the rows of `build/deploys.toml`.
pub struct Deploys<G, S> {
    /// The workflows.
    pub rows: Vec<DeployRow>,
    /// Where their runs are read.
    pub github: Arc<G>,
    /// The open rows each member owns.
    pub staffed: S,
    /// The tasks and the pull requests they link.
    pub staff: Arc<KeptStaff>,
    /// The tasks' logs.
    pub store: Arc<Store>,
    /// What the logs are written with.
    pub settings: Settings,
    /// What was heard between two looks.
    pub heard: Heard,
    /// Where the page reads those that go on.
    pub underway: Arc<Underway>,
    /// Each workflow's read at the last pass.
    pub tried: Vec<Tried>,
}

/// What the deployments duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeploysTold {
    /// Of each workflow and event read before, the listed runs that had ended, each with the attempt that did.
    #[serde(default)]
    pub ended: BTreeMap<String, BTreeMap<u64, u64>>,
    /// Of each workflow and event, the runs that go on, and those whose end is not written yet.
    #[serde(default)]
    pub going: BTreeMap<String, BTreeSet<u64>>,
    /// Who started a run that is not known to have ended.
    #[serde(default)]
    pub started: BTreeMap<RunRef, Starter>,
}

/// The member whose command started a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Starter {
    /// Its name.
    pub member: MemberName,
    /// When the duty heard of it.
    pub since: Timestamp,
}

/// Why an ended run is not in its task's log.
#[derive(Debug, Error)]
enum NotWritten {
    /// GitHub did not say which pull request its commit came with.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// The tasks did not read.
    #[error(transparent)]
    Tasks(#[from] Refusal),
    /// The log was not written.
    #[error(transparent)]
    Log(#[from] LoadError),
}

impl<G: GitHub, S: Staffed> Deploys<G, S> {
    /// Writes the end of each run of `row` that `event` started and `told` does not hold ended, and counts it from then
    /// on. The first look at such runs writes nothing: they ended before anybody followed them. One that is not written
    /// is tried again at the next look. Those that go on are followed until they end, also past the list's end.
    fn look(
        &self,
        row: &DeployRow,
        event: &str,
        told: &mut DeploysTold,
    ) -> Result<(), GitHubError> {
        let key = row.key(event);
        let mut runs = self.github.runs(&row.repo, &row.workflow, event, None)?;
        let mut follow = told.going.remove(&key).unwrap_or_default();
        follow.retain(|id| runs.iter().all(|run| run.id != *id));
        let mut running = self.underway.of_workflow(&key);
        running.retain(|one| follow.contains(&one.run.id));
        for id in follow.clone() {
            match self.github.workflow_run(&row.run(id), &row.workflow) {
                Ok(run) => {
                    follow.remove(&id);
                    running.retain(|one| one.run.id != id);
                    runs.push(run);
                }
                Err(error) => {
                    tracing::warn!(%error, run = %row.run(id), "co daemon: a deployment that goes on did not read");
                    if error.answered() {
                        follow.remove(&id);
                        running.retain(|one| one.run.id != id);
                    }
                }
            }
        }
        let before = told.ended.get(&key);
        let mut ended = BTreeMap::new();
        for run in &runs {
            let link = row.run(run.id);
            let starter = told.started.get(&link).map(|starter| &starter.member);
            let Some(how) = &run.conclusion else {
                follow.insert(run.id);
                if let Some(mut one) = self.running(row, run, &key, starter) {
                    if one.usual.is_empty() && !one.tasks.is_empty() {
                        one.usual = self.usual(row, &runs);
                    }
                    running.push(one);
                }
                continue;
            };
            let known =
                before.is_none_or(|before| before.get(&run.id) == Some(&run.attempt));
            if !known {
                let deployed = Deployed {
                    run: link.clone(),
                    attempt: run.attempt,
                    name: row.name.clone(),
                    how: how.clone(),
                    started: run.started,
                    ended: run.changed,
                };
                if let Err(error) = self.write(&deployed, &run.head, starter) {
                    tracing::warn!(%error, run = %link, "co daemon: a deployment's end is in no task's log yet");
                    follow.insert(run.id);
                    continue;
                }
            }
            told.started.remove(&link);
            ended.insert(run.id, run.attempt);
        }
        told.ended.insert(key.clone(), ended);
        told.going.insert(key.clone(), follow);
        self.underway.replace(&key, running);
        Ok(())
    }

    /// `run` as it goes on, with its steps; none while nobody can say which tasks it belongs to. What GitHub did not
    /// answer stays as it was read before under `key`.
    fn running(
        &self,
        row: &DeployRow,
        run: &WorkflowRun,
        key: &str,
        starter: Option<&MemberName>,
    ) -> Option<Running> {
        let link = row.run(run.id);
        let before = self
            .underway
            .of_workflow(key)
            .into_iter()
            .find(|one| one.run == link);
        let tasks = match before
            .as_ref()
            .filter(|one| one.starter.as_ref() == starter)
        {
            Some(one) => one.tasks.clone(),
            None => match self.tasks(&row.repo, &run.head, starter) {
                Ok(tasks) => tasks,
                Err(error) => {
                    tracing::warn!(%error, run = %link, "co daemon: a deployment that goes on has no task yet");
                    return before;
                }
            },
        };
        let usual = before
            .as_ref()
            .map(|one| one.usual.clone())
            .unwrap_or_default();
        // Nothing shows the steps of a run of no task.
        let steps = match tasks.is_empty() {
            true => Vec::new(),
            false => match self.github.job_attempts(&row.repo, run.id) {
                Ok(jobs) => {
                    let latest =
                        jobs.into_iter().filter(|job| job.attempt == run.attempt);
                    latest.map(Step::from).collect()
                }
                Err(error) => {
                    tracing::warn!(%error, run = %link, "co daemon: a deployment's steps did not read");
                    before.map(|one| one.steps).unwrap_or_default()
                }
            },
        };
        Some(Running {
            run: link,
            head: run.head.clone(),
            name: row.name.clone(),
            started: run.started,
            starter: starter.cloned(),
            tasks,
            steps,
            usual,
        })
    }

    /// What a run of `row` takes, from the newest of `runs` that passed at once; nothing where GitHub does not answer.
    fn usual(&self, row: &DeployRow, runs: &[WorkflowRun]) -> Usual {
        let passed = runs.iter().filter(|run| {
            run.attempt == 1 && run.conclusion == Some(Conclusion::Success)
        });
        let passed: Vec<u64> = passed.take(Usual::MOST).map(|run| run.id).collect();
        if passed.len() < Usual::LEAST {
            return Usual::default();
        }
        let steps = |id: u64| {
            let jobs = self.github.job_attempts(&row.repo, id)?;
            Ok(jobs.into_iter().map(Step::from).collect())
        };
        let read: Result<_, GitHubError> = passed.into_iter().map(steps).collect();
        read.map(Usual::of).unwrap_or_else(|error| {
            tracing::warn!(%error, workflow = %row.workflow, "co daemon: what a deployment takes did not read");
            Usual::default()
        })
    }

    /// Writes `deployed`, a run of the commit `head`, into the log of each task it belongs to; one of no task is said in
    /// the daemon's log, where alone it stands.
    fn write(
        &self,
        deployed: &Deployed,
        head: &Sha,
        starter: Option<&MemberName>,
    ) -> Result<(), NotWritten> {
        let tasks = self.tasks(&deployed.run.repo, head, starter)?;
        if tasks.is_empty() {
            tracing::warn!(run = %deployed.run, how = ?deployed.how, "co daemon: a deployment's end belongs to no task");
        }
        for task in tasks {
            self.log(&task, deployed)?;
        }
        Ok(())
    }

    /// The open tasks a run of `head` in `repo` belongs to: the one its starter has rows in; where that is none or
    /// several, those that link the pull request the commit came with, and of these only the starter's.
    fn tasks(
        &self,
        repo: &Repo,
        head: &Sha,
        starter: Option<&MemberName>,
    ) -> Result<BTreeSet<String>, NotWritten> {
        let rows = starter
            .map(|member| self.staffed.rows(member.as_str()))
            .unwrap_or_default();
        let own: BTreeSet<String> = rows.into_iter().map(|row| row.task).collect();
        if own.len() == 1 {
            return Ok(own);
        }
        let landed = self.github.merged(repo, head, None)?;
        let brought = landed.into_iter().find(|landed| landed.commit == *head);
        let Some(pr) = brought.and_then(|landed| landed.pr) else {
            return Ok(BTreeSet::new());
        };
        let mut linking: BTreeSet<String> = self.staff.read(|index, _| {
            let links = index.open().filter(|task| task.prs.contains_key(&pr));
            links.map(|task| task.id.clone()).collect()
        })?;
        if !own.is_empty() {
            linking.retain(|task| own.contains(task));
        }
        Ok(linking)
    }

    /// Writes `deployed` into the log of `task`, unless it is there or the task closed meanwhile.
    fn log(&self, task: &str, deployed: &Deployed) -> Result<(), LoadError> {
        let set = self.settings.now();
        self.store.write(|write| {
            let task = write.load(task)?;
            if !task.open() || task.ran(&deployed.run, deployed.attempt) {
                return Ok(());
            }
            let writer = Writer {
                session: &Session::watcher(),
                routing: &set.config.routing,
                carry: &mut NoCarry,
            };
            write.append(&task.id, deployed.clone().into(), writer, None)?;
            Ok(())
        })
    }
}

impl<G: GitHub + Send + Sync + 'static, S: Staffed + Send + 'static> Duty
    for Deploys<G, S>
{
    const NAME: &'static str = "deploys";
    const EVERY: Duration = EVERY;

    type Told = DeploysTold;
    type Error = Infallible;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.underway.starts_unseen().then(|| now + STEPS)
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.heard.rung.taken())
    }

    /// A workflow whose runs do not read keeps its record for the next pass.
    fn pass(
        &mut self,
        told: &mut DeploysTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        let heard = mem::take(&mut *self.heard.started.lock().whole());
        for (run, member) in heard {
            told.started
                .entry(run)
                .or_insert(Starter { member, since: now });
        }
        let mut tried = Tries::default();
        for row in &self.rows {
            for event in &row.events {
                let failed = self.look(row, event, told).err().map(|error| {
                    tracing::warn!(%error, runs = %row.key(event), "co daemon: a workflow's deployments did not read");
                    format!("{}: {error}", row.workflow)
                });
                tried.add(row.runs(event), TEAM_LEAD, failed);
            }
        }
        self.tried = tried.all();
        told.started
            .retain(|_, starter| now.duration_since(starter.since) < KEPT);
        Ok(Vec::new())
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
