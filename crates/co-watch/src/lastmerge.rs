//! Rows whose requests are all in: once the last open pull request linked for a taken row merges, the member who took it
//! gets one open ask to end the row or to say what is left. While the row stands it is asked again when its change may be
//! live: one of co's own code when another version of co serves, any other each day. The ask ends with `co finish`, and the watcher takes it back
//! once the row ends, changes hands or has an open request again.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::time::Duration;

use co_core::company::PROGRAM_REPOSITORY;
use co_core::{At, PrState, PullRequestRef, Refusal};
use co_messages::members::{KeptStaff, Staff as _};
use co_messages::messages::record::Wake;
use co_messages::msg::notices::{NoticeError, WatcherSends};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Take, Task, TaskFile, Tasks as _};
use co_store::{Plan, Row};
use indexmap::IndexMap;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, News, Tell};
use crate::leadlast::TaskNews;

/// How often the rows are read with no change of a task, at least: a plan that did not read is read again.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// How long after the last merge, and after each ask since, a row that changes other code than co's is asked about again.
const EACH: SignedDuration = SignedDuration::from_hours(24);

/// The duty: one pass at each change of a task.
pub struct LastMerge {
    /// The staff, whose tasks the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The store, whose plans it reads.
    pub store: Arc<ReadStore>,
    /// Takes an ask back.
    pub sends: WatcherSends,
    /// The version of co that serves.
    pub version: String,
}

/// When rows are asked about.
#[derive(Clone, Copy)]
pub(crate) struct Moment<'v> {
    pub(crate) now: Timestamp,
    /// The version of co that serves.
    pub(crate) version: &'v str,
}

/// What an ask came with, so that the next one comes once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum With {
    /// The version of co that served, of a row with a merged request of its code.
    Version(String),
    /// How many days had passed since the last merge.
    Day(i64),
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
    /// What it came with; none in a line of an earlier version.
    #[serde(default)]
    with: Option<With>,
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
        let rows = task.merged_rows(coming).into_iter();
        let rows = rows.map(|(row, merged)| {
            let merged = merged.into_iter().map(|(pr, at)| (pr.clone(), at));
            (row.to_owned(), merged.collect())
        });
        let rows: BTreeMap<String, Vec<(PullRequestRef, At)>> = rows.collect();
        (!rows.is_empty()).then(|| Merged {
            task: task.id.clone(),
            takes: task.row_takes.clone(),
            rows,
        })
    }

    /// The members, by the names in the owner cells of `plan`, whose ask names `pr`.
    pub(crate) fn askers_of(&self, pr: &PullRequestRef, plan: &Plan, moment: Moment<'_>) -> Vec<String> {
        let asks = self
            .asks(plan, moment)
            .into_values()
            .filter(|ask| ask.merged.contains(pr));
        asks.map(|ask| ask.member).collect()
    }

    /// The ask that each row of `plan` calls for at `moment`.
    fn asks(&self, plan: &Plan, moment: Moment<'_>) -> BTreeMap<String, Ask> {
        let asks = self.rows.iter().filter_map(|(id, merged)| {
            let row = plan.unfinished_row(id)?;
            Some((id.clone(), self.ask(&row, merged, moment)?))
        });
        asks.collect()
    }

    /// The ask about `row`; none while nobody has it, a person holds it, or none of `merged` came since it was taken.
    fn ask(&self, row: &Row, merged: &[(PullRequestRef, At)], moment: Moment<'_>) -> Option<Ask> {
        let member = row.taker().filter(|_| row.on_hold().is_none())?;
        let taken = row.taken_in(&self.takes)?.at;
        let merged = merged.iter().filter(|(_, at)| *at >= taken);
        let last = merged.clone().map(|(_, at)| *at).max()?;
        let of_co = |(pr, _): &(PullRequestRef, At)| pr.repo.as_str() == PROGRAM_REPOSITORY;
        let with = match merged.clone().any(of_co) {
            true => With::Version(moment.version.to_owned()),
            false => With::Day(moment.now.duration_since(last.into()).as_hours() / EACH.as_hours()),
        };
        let merged: BTreeSet<PullRequestRef> = merged.map(|(pr, _)| pr.clone()).collect();
        let (task, id) = (&self.task, row.id());
        let links: String = merged.iter().map(|pr| format!("- {pr}\n")).collect();
        Some(Ask {
            member: member.to_owned(),
            text: format!(
                "Each request linked for your row `{id}` of {task} is merged:\n{links}Is it live, and did you see it \
                 work? `bin/co finish {task} {id} --seen \"<what, where, what it showed>\"` ends the row, and what \
                 waits for it starts. Is something left? Link its next request with `bin/co pr link`. Not live yet, or \
                 more to come? Answer `bin/co msg taken` with this message's id: you are asked again later."
            ),
            merged,
            with: Some(with),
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

    fn pass(&mut self, told: &mut LastMergeTold, now: Timestamp) -> Result<Vec<Tell>, LastMergeError> {
        let merged: Vec<Merged> = self
            .staff
            .read(|index, _| index.tasks().filter_map(Merged::of).collect())?;
        let directory = self.staff.reach()?.directory;
        let version = &self.version;
        let moment = Moment { now, version };
        let mut wanted = BTreeMap::new();
        for merged in merged {
            let id = merged.task.clone();
            let asks = match self.plan(&id) {
                Ok(plan) => merged.asks(&plan, moment),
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
