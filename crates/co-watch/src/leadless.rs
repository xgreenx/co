//! Tasks nobody leads on: an open task whose team lead and manager have all left the staff, and one whose plan has no
//! unfinished row left. The managers hear of each once, with the command that mends it, and again only once the lack was
//! mended and came back.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    FileStamp,
    MANAGER,
    TEAM_LEAD,
};
use co_messages::messages::{
    mailroom::Mailroom,
    record::Wake,
    room::{
        Part,
        Room,
    },
};
use co_store::{
    roster::Roster,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Step,
        Task,
        TaskFile,
        Tasks as _,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    News,
    PassError,
    Tell,
    news::CountNews,
};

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
    /// Each of its team leads and managers left the staff.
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

impl Leadless {
    /// What `task` lacks; nothing for one at its intake or triage, which the managers lead, or one on pause.
    fn lacks(&self, task: &Task, roster: &Roster) -> Result<BTreeSet<Lack>, StoreError> {
        let mut lacks = BTreeSet::new();
        if !task.open()
            || task.paused.is_some()
            || matches!(task.step(), Step::Intake | Step::Triage)
        {
            return Ok(lacks);
        }
        // A session the task names and the staff never hired, such as the first one of a new company, still leads it.
        let left: BTreeSet<String> = roster
            .former()
            .map(|(session, _)| session)
            .filter(|session| task.members.contains_key(*session))
            .map(str::to_owned)
            .collect();
        if task.lead(&left).is_none() {
            lacks.insert(Lack::Lead);
        }
        if task.step() == Step::Execution {
            let rows = self.store.plan(&task.id)?.rows();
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
    const EVERY: Duration = IDLE;
    type Told = LeadlessTold;
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let count = |room: &Room, _: &Mailroom| {
            [Part::Store, Part::Staff].map(|part| room.moves(part))
        };
        Ok(Some(Box::new(Changes {
            store: Arc::clone(&self.store),
            moves: Box::new(CountNews::since(None, &self.room, count)),
            seen: None,
        })))
    }

    fn pass(
        &mut self,
        told: &mut LeadlessTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let tasks = self.store.tasks()?.tasks;
        let roster = self.store.roster()?;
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
    /// The changes of the store and the staff.
    moves: Box<dyn News>,
    /// None before the first look, and after one that failed, which the pass tells of.
    seen: Option<Seen>,
}

impl Changes {
    fn look(&self) -> Result<Seen, PassError> {
        let stands = |task: &Arc<Task>| {
            let path = self
                .store
                .root()
                .join(&task.id)
                .join(TaskFile::Plan.to_string());
            let stamp =
                FileStamp::of(&path).map_err(|source| StoreError::Io { path, source })?;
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
        let roster = self.store.roster()?;
        Ok(Seen {
            tasks: tasks
                .iter()
                .filter(|task| task.open())
                .map(stands)
                .collect::<Result<_, StoreError>>()?,
            staff: roster
                .members()
                .iter()
                .map(|member| member.session.clone())
                .collect(),
        })
    }
}

impl News for Changes {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            self.moves.wait()?;
            let look = self.look().ok();
            if look.is_none() || look != self.seen {
                self.seen = look;
                return Ok(());
            }
        }
    }
}
