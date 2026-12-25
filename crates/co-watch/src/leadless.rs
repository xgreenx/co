//! Tasks nobody leads on: an open task whose team lead and manager have all left the staff, and one whose plan has no
//! unfinished row left. The managers hear of each once, with the command that mends it, and again only once the lack was
//! mended and came back.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use co_core::{FileStamp, MANAGER, TEAM_LEAD};
use co_messages::messages::record::Wake;
use co_messages::messages::room::{Part, Room};
use co_store::Plan;
use co_store::roster::{Roster, RosterError};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Step, Task, TaskFile, Tasks as _};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, News, Tell};

/// How long the duty sleeps when the store says nothing: a change it missed is told after a day at most.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// The duty: one pass at each change of the tasks or of the staff.
pub struct Leadless {
    /// The tasks, their plans and the roster.
    pub store: Arc<ReadStore>,
    /// Counts the changes of the store and the staff.
    pub room: Arc<Room>,
}

/// What a task lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lack {
    /// Nobody on the staff leads it.
    Lead,
    /// Its plan has rows, and none is unfinished.
    Rows,
}

/// What the duty keeps between passes: what each task lacked at the last pass, all of it told.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LeadlessTold {
    #[serde(default)]
    told: BTreeMap<String, BTreeSet<Lack>>,
}

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum LeadlessError {
    /// The tasks or a plan did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
}

impl Leadless {
    /// What `task` lacks; nothing for one at its intake or triage, which the managers lead, or one on pause.
    fn lacks(&self, task: &Task, roster: &Roster) -> Result<BTreeSet<Lack>, StoreError> {
        let mut lacks = BTreeSet::new();
        if !task.open() || task.paused.is_some() || matches!(task.step(), Step::Intake | Step::Triage) {
            return Ok(lacks);
        }
        if task.standing_lead(roster).is_none() {
            lacks.insert(Lack::Lead);
        }
        if task.step() == Step::Execution {
            let rows = Plan::from(self.store.text(&task.id, TaskFile::Plan)?.as_str()).rows();
            if !rows.is_empty() && !rows.iter().any(|row| row.unfinished()) {
                lacks.insert(Lack::Rows);
            }
        }
        Ok(lacks)
    }
}

impl Lack {
    /// What the managers read of `task`, which lacks this.
    fn said(self, task: &Task) -> String {
        let id = &task.id;
        match self {
            Lack::Lead => format!(
                "{id} has no team lead or manager on the staff. Give it one: `co assign {id} {TEAM_LEAD} <session> --name \
             <name>`."
            ),
            Lack::Rows => {
                let walk = task.walk();
                let next = walk
                    .iter()
                    .skip_while(|step| **step != task.step())
                    .nth(1)
                    .unwrap_or(&Step::Done);
                format!(
                    "{id} has no unfinished row left in its plan. Move it on with `co step {id} {next}`, or write the rows \
                 that are left with `co plan {id} plan.md --base-file <copy> --body-file <file>`."
                )
            }
        }
    }
}

impl Duty for Leadless {
    const NAME: &'static str = "leadless";
    type Told = LeadlessTold;
    type Error = LeadlessError;

    fn every(&self, _: Timestamp) -> Duration {
        IDLE
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(Changes {
            store: Arc::clone(&self.store),
            room: Arc::clone(&self.room),
            moves: None,
            seen: None,
        })))
    }

    fn pass(&mut self, told: &mut LeadlessTold, _: Timestamp) -> Result<Vec<Tell>, LeadlessError> {
        let tasks = self.store.tasks()?.tasks;
        let roster = Roster::of(&*self.store)?;
        let mut now = BTreeMap::new();
        let mut list = String::new();
        for task in &tasks {
            let lacks = self.lacks(task, &roster)?;
            if lacks.is_empty() {
                continue;
            }
            let before = told.told.get(&task.id);
            let new = lacks
                .iter()
                .filter(|lack| before.is_none_or(|before| !before.contains(lack)));
            list.extend(new.map(|lack| format!("- {}\n", lack.said(task))));
            now.insert(task.id.clone(), lacks);
        }
        told.told = now;
        if list.is_empty() {
            return Ok(Vec::new());
        }
        let text = format!("Tasks nobody leads on:\n{list}");
        Ok(vec![Tell::notice(MANAGER, text, Wake::Now)])
    }
}

/// What a pass reads, as far as a change of it may change what the tasks lack.
#[derive(PartialEq)]
struct Seen {
    /// Each open task, as far as a lack goes.
    tasks: BTreeMap<String, Stands>,
    /// The sessions on the staff.
    staff: BTreeSet<String>,
}

/// An open task, as far as what it lacks goes.
#[derive(PartialEq)]
struct Stands {
    step: Step,
    paused: bool,
    /// Its plan file.
    plan: Option<FileStamp>,
    /// The sessions it names, with their roles.
    members: Vec<(String, String)>,
}

/// What wakes the duty: a change of the store or of the staff that may change what a task lacks. A session that only
/// begins or ends a turn changes nothing of it.
struct Changes {
    store: Arc<ReadStore>,
    room: Arc<Room>,
    /// The counts of the store's and the staff's changes at the last look.
    moves: Option<[u64; 2]>,
    /// None before the first look, and after one that failed, which the pass tells of.
    seen: Option<Seen>,
}

impl Changes {
    fn look(&self) -> Result<Seen, LeadlessError> {
        let stands = |task: &Arc<Task>| {
            let path = self.store.root().join(&task.id).join(TaskFile::Plan.to_string());
            let stamp = FileStamp::of(&path).map_err(|source| StoreError::Io { path, source })?;
            let members = task
                .members
                .iter()
                .map(|(session, role)| (session.clone(), role.clone()));
            let stands = Stands {
                step: task.step(),
                paused: task.paused.is_some(),
                plan: stamp,
                members: members.collect(),
            };
            Ok((task.id.clone(), stands))
        };
        let tasks = self.store.tasks()?.tasks;
        let roster = Roster::of(&*self.store)?;
        Ok(Seen {
            tasks: tasks
                .iter()
                .filter(|task| task.open())
                .map(stands)
                .collect::<Result<_, StoreError>>()?,
            staff: roster.members().iter().map(|member| member.session.clone()).collect(),
        })
    }
}

impl News for Changes {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let seen = self.moves;
            let moves = self.room.wait(Instant::now() + IDLE, |_| {
                let moves = [self.room.moves(Part::Store), self.room.moves(Part::Staff)];
                (seen != Some(moves)).then_some(moves)
            });
            let Some(moves) = moves else {
                return Ok(());
            };
            self.moves = Some(moves);
            let look = self.look().ok();
            if look.is_none() || look != self.seen {
                self.seen = look;
                return Ok(());
            }
        }
    }
}
