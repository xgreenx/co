//! The rows that a closed task's plan left open, which its lead hears of.

use std::{
    collections::BTreeMap,
    fmt,
    sync::Arc,
    time::Duration,
};

use co_core::MANAGER;
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use co_store::{
    Row,
    roster::Absent,
    settings::Settings,
    store::ReadStore,
    task::{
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

use crate::{
    day::{
        DAY,
        NextDay as _,
    },
    duty::{
        Duty,
        PassError,
        RETRY,
        Tell,
    },
    tried::{
        PATIENCE,
        Tried,
        TryKey,
    },
};

/// The duty: one pass as each UTC day starts, over the plan of each task that closed since the last one.
pub struct LeftRows {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The settings, which say who is off.
    pub settings: Settings,
    /// The store, whose plans it reads.
    pub store: Arc<ReadStore>,
    /// Each plan's read at the last pass.
    pub tried: Vec<Tried>,
}

/// What the duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LeftTold {
    /// When the last pass ran, which told every close before it. The first pass, with none, tells nothing.
    #[serde(default)]
    pub at: Option<Timestamp>,
    /// The tasks whose plan did not read at that pass, each with the last pass that read it.
    #[serde(default)]
    pub unread: BTreeMap<String, Option<Timestamp>>,
}

/// A task as a pass reads it beside its plan.
struct Planned {
    id: String,
    /// Who hears of its rows: its lead, else the managers.
    lead: String,
    /// When it closed.
    closed: Timestamp,
}

impl Planned {
    /// None for an open task.
    fn of(task: &Task, gone: &Absent) -> Option<Planned> {
        let closed = task.steps.last().filter(|_| !task.open())?;
        Some(Planned {
            id: task.id.clone(),
            lead: task.lead(gone).unwrap_or(MANAGER).to_owned(),
            closed: closed.at.into(),
        })
    }
}

/// A row in a notice: whose it is, its state and the start of its label.
struct Listed<'r>(&'r Row);

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Listed(row) = self;
        let state = row.state.as_deref().filter(|state| !state.is_empty());
        write!(
            f,
            "{}, {}: {}",
            row.own_part().trim(),
            state.unwrap_or("no state"),
            Row::cut(&row.label)
        )
    }
}

impl Duty for LeftRows {
    const NAME: &'static str = "left-rows";
    const EVERY: Duration = DAY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = LeftTold;
    type Error = PassError;

    /// When the next UTC day starts, or after [`RETRY`] where a plan did not read.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        let failed = self.tried.iter().any(|plan| plan.failed.is_some());
        let retry = failed.then(|| now + RETRY);
        retry.into_iter().chain(now.next_day()).min()
    }

    fn pass(
        &mut self,
        told: &mut LeftTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let tasks: Vec<Planned> = self.staff.read(|index, roster| {
            let gone = roster.gone(&self.settings.now().limits);
            let closed = index.tasks().filter_map(|task| Planned::of(task, &gone));
            closed.collect()
        })?;
        let mut left = Vec::new();
        let mut tried = Vec::new();
        let mut unread = BTreeMap::new();
        for task in tasks {
            let last = told.unread.get(&task.id).copied().unwrap_or(told.at);
            if last.is_none_or(|last| task.closed <= last) {
                continue;
            }
            let plan = self.store.plan(&task.id);
            tried.push(Tried {
                key: TryKey::of("plan", &task.id),
                what: format!(
                    "the read of {}'s {}, for its open rows",
                    task.id,
                    TaskFile::Plan
                ),
                to: task.lead.clone(),
                patience: PATIENCE,
                failed: plan.as_ref().err().map(ToString::to_string),
            });
            let plan = match plan {
                Ok(plan) => plan,
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "co_watch::leftrows::LeftRows::pass: a plan did not read");
                    unread.insert(task.id, last);
                    continue;
                }
            };
            let open = plan.open_rows();
            let open: String = open
                .iter()
                .map(|row| format!("- {}\n", Listed(row)))
                .collect();
            if !open.is_empty() {
                let text = format!(
                    "{} closed with these rows of its {} open. Move each to an open task, or drop it:\n{open}",
                    task.id,
                    TaskFile::Plan
                );
                left.push(Tell::notice(task.lead, text, Wake::Now));
            }
        }
        told.at = Some(now);
        told.unread = unread;
        self.tried = tried;
        Ok(left)
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
