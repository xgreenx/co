//! Rows whose requests are all in: once the last open pull request linked for a taken row merges, the member who took it
//! gets one open ask to end the row or to say what is left. The ask ends with `co finish`, and the watcher takes it back
//! once the row ends, changes hands or has an open request again.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::time::Duration;

use co_core::{At, PrState, PullRequestRef, Refusal};
use co_messages::members::{KeptStaff, Staff as _};
use co_messages::messages::record::Wake;
use co_messages::msg::notices::{NoticeError, WatcherSends};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Take, Task, TaskFile, Tasks as _};
use co_store::{Plan, Row};
use indexmap::IndexMap;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, News, Tell};
use crate::leadlast::TaskNews;

/// How often the rows are read with no change of a task, at least: a plan that did not read is read again.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// The duty: one pass at each change of a task.
pub struct LastMerge {
    /// The staff, whose tasks the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The store, whose plans it reads.
    pub store: Arc<ReadStore>,
    /// Takes an ask back.
    pub sends: WatcherSends,
}

/// The asks made, by task and row. One that was answered stays, so the same merges are not asked about again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LastMergeTold(BTreeMap<String, BTreeMap<String, Ask>>);

/// An ask that was made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Ask {
    /// Whom it asks, by the name in the row's owner cell.
    member: String,
    /// The merged requests it names.
    merged: BTreeSet<PullRequestRef>,
    /// What it says.
    text: String,
}

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum LastMergeError {
    /// The tasks or the staff did not read.
    #[error(transparent)]
    Staff(#[from] Refusal),
    /// An ask was not taken back.
    #[error(transparent)]
    Taking(#[from] NoticeError),
}

/// The merged requests of one task's rows that have no open one, by row, each with when its merge was recorded.
pub(crate) struct Merged {
    task: String,
    /// The takes that wrote its owner cells, by row.
    takes: IndexMap<String, Take>,
    rows: BTreeMap<String, Vec<(PullRequestRef, At)>>,
}

impl Merged {
    /// Those of `task`; none where it is over or no row of it has one.
    fn of(task: &Task) -> Option<Merged> {
        Merged::with(task, None)
    }

    /// The same once `coming`, a request and when it merged, is recorded.
    pub(crate) fn with(task: &Task, coming: Option<(&PullRequestRef, At)>) -> Option<Merged> {
        if !task.open() {
            return None;
        }
        let mut rows: BTreeMap<String, Vec<(PullRequestRef, At)>> = BTreeMap::new();
        let mut open = BTreeSet::new();
        for (pr, row) in task
            .pr_rows
            .iter()
            .flat_map(|(pr, rows)| rows.iter().map(move |row| (pr, row)))
        {
            if let Some((_, at)) = coming.filter(|(coming, _)| *coming == pr) {
                rows.entry(row.clone()).or_default().push((pr.clone(), at));
                continue;
            }
            match task.settled.get(pr) {
                None => {
                    open.insert(row);
                }
                Some(settled) if settled.body.state == PrState::Merged => {
                    rows.entry(row.clone()).or_default().push((pr.clone(), settled.at));
                }
                Some(_) => {}
            }
        }
        rows.retain(|row, _| !open.contains(row));
        (!rows.is_empty()).then(|| Merged {
            task: task.id.clone(),
            takes: task.row_takes.clone(),
            rows,
        })
    }

    /// The members, by the names in the owner cells of `plan`, whose ask names `pr`.
    pub(crate) fn askers_of(&self, pr: &PullRequestRef, plan: &Plan) -> Vec<String> {
        let asks = self.asks(plan).into_values().filter(|ask| ask.merged.contains(pr));
        asks.map(|ask| ask.member).collect()
    }

    /// The ask that each row of `plan` calls for now.
    fn asks(&self, plan: &Plan) -> BTreeMap<String, Ask> {
        let asks = self.rows.iter().filter_map(|(id, merged)| {
            let row = plan.unfinished_row(id)?;
            Some((id.clone(), self.ask(&row, merged)?))
        });
        asks.collect()
    }

    /// The ask about `row`; none while nobody has it, a person holds it, or none of `merged` came since it was taken.
    fn ask(&self, row: &Row, merged: &[(PullRequestRef, At)]) -> Option<Ask> {
        let member = row.taker().filter(|_| row.on_hold().is_none())?;
        let taken = row.taken_in(&self.takes)?.at;
        let merged = merged.iter().filter(|(_, at)| *at >= taken);
        let merged: BTreeSet<PullRequestRef> = merged.map(|(pr, _)| pr.clone()).collect();
        if merged.is_empty() {
            return None;
        }
        let (task, id) = (&self.task, row.id());
        let links: String = merged.iter().map(|pr| format!("- {pr}\n")).collect();
        Some(Ask {
            member: member.to_owned(),
            text: format!(
                "Each request linked for your row `{id}` of {task} is merged:\n{links}Is the row done? `bin/co finish \
                 {task} {id}` ends it, and what waits for it starts. Is something left? Link its next request with \
                 `bin/co pr link`, or answer `bin/co msg taken` with this message's id: you are asked again after the \
                 next merge."
            ),
            merged,
        })
    }
}

impl Duty for LastMerge {
    const NAME: &'static str = "last-merge";
    type Told = LastMergeTold;
    type Error = LastMergeError;

    fn every(&self, _now: Timestamp) -> Duration {
        EVERY
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(TaskNews::of(&self.sends.room))))
    }

    fn pass(&mut self, told: &mut LastMergeTold, _now: Timestamp) -> Result<Vec<Tell>, LastMergeError> {
        let merged: Vec<Merged> = self
            .staff
            .read(|index, _| index.tasks().filter_map(Merged::of).collect())?;
        let directory = self.staff.reach()?.directory;
        let mut wanted = BTreeMap::new();
        for merged in merged {
            let id = merged.task.clone();
            let asks = match self.plan(&id) {
                Ok(plan) => merged.asks(&plan),
                Err(error) => {
                    tracing::warn!(task = %id, %error, "co_watch::lastmerge: a plan did not read");
                    told.0.get(&id).cloned().unwrap_or_default()
                }
            };
            wanted.insert(id, asks);
        }
        let mut tells = Vec::new();
        for (task, asks) in &told.0 {
            for (row, ask) in asks {
                if wanted.get(task).and_then(|asks| asks.get(row)) != Some(ask) {
                    self.sends.take_back(&ask.text)?;
                }
            }
        }
        for (task, asks) in &wanted {
            for (row, ask) in asks {
                if told.0.get(task).and_then(|asks| asks.get(row)) == Some(ask) {
                    continue;
                }
                for to in directory.resolve(&ask.member).unwrap_or_default() {
                    tells.push(Tell::owed(&to, &ask.text, Wake::Now));
                }
            }
        }
        wanted.retain(|_, asks| !asks.is_empty());
        told.0 = wanted;
        Ok(tells)
    }
}

impl LastMerge {
    fn plan(&self, task: &str) -> Result<Plan, StoreError> {
        Ok(Plan::from(self.store.text(task, TaskFile::Plan)?.as_str()))
    }
}
