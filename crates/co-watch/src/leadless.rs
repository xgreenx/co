//! Tasks nobody leads on: an open task whose team lead and manager have all left the staff, and one whose plan has no
//! unfinished row left. The managers hear of each once, with the command that mends it, and again only once the task
//! changes.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use co_core::{MANAGER, TEAM_LEAD};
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

/// A task as it stood when its lack was told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lacking {
    /// What it lacked.
    lacks: BTreeSet<Lack>,
    /// How many events its log had then: one more is a change.
    events: usize,
}

/// What the duty keeps between passes: each task whose lack it told, as it stood then.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LeadlessTold {
    #[serde(default)]
    told: BTreeMap<String, Lacking>,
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
                 that are left with `co plan {id}`."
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
            room: Arc::clone(&self.room),
            seen: None,
        })))
    }

    fn pass(&mut self, told: &mut LeadlessTold, _: Timestamp) -> Result<Vec<Tell>, LeadlessError> {
        let tasks = self.store.tasks()?.tasks;
        let roster = Roster::of(&*self.store)?;
        let mut now = BTreeMap::new();
        let mut tells = Vec::new();
        for task in &tasks {
            let lacks = self.lacks(task, &roster)?;
            if lacks.is_empty() {
                continue;
            }
            let lacking = Lacking {
                lacks,
                events: task.events.len(),
            };
            let before = told.told.get(&task.id);
            let new = lacking.lacks.iter().filter(|lack| {
                before.is_none_or(|before| before.events != lacking.events || !before.lacks.contains(lack))
            });
            tells.extend(new.map(|lack| Tell::notice(MANAGER, lack.said(task), Wake::Now)));
            now.insert(task.id.clone(), lacking);
        }
        told.told = now;
        Ok(tells)
    }
}

/// What wakes the duty: a change of the store or of the staff.
struct Changes {
    room: Arc<Room>,
    /// The counts of both at the last wake.
    seen: Option<[u64; 2]>,
}

impl News for Changes {
    fn wait(&mut self) -> io::Result<()> {
        let seen = self.seen;
        let moves = self.room.wait(Instant::now() + IDLE, |_| {
            let moves = [self.room.moves(Part::Store), self.room.moves(Part::Staff)];
            (seen != Some(moves)).then_some(moves)
        });
        if let Some(moves) = moves {
            self.seen = Some(moves);
        }
        Ok(())
    }
}
