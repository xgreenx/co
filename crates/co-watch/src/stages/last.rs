//! How far each open row was when it was last told, on the disk: a new start of the daemon knows it before GitHub is read.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::PathBuf,
    sync::Mutex,
};

use co_core::{
    TaskId,
    Whole as _,
};
use co_ledger::stages::Standing;
use co_store::order::Subtask;

use crate::state::StateFile;

type Rows = BTreeMap<Subtask, Standing>;

/// How far each open row was when it was last told.
#[derive(Debug)]
pub struct LastTold(Mutex<StateFile<Rows>>);

impl LastTold {
    /// Its file, in the daemon's folder of the store.
    pub const FILE: &str = "last-stages.json";

    /// What stands at `path`. A file that does not read holds nothing: the log says so, and the next answer is written over
    /// it.
    pub fn open(path: PathBuf) -> LastTold {
        let file = StateFile::open(path.clone()).unwrap_or_else(|error| {
            tracing::warn!(%error, "co_watch::stages: how far the rows were is not known");
            StateFile::fresh(path)
        });
        LastTold(Mutex::new(file))
    }

    /// Has each row of `told` that waits do so since it was first told to wait.
    pub(crate) fn date(&self, told: &mut Rows) {
        let file = self.0.lock().whole();
        for (row, stood) in told {
            let before = file.state().get(row).and_then(|before| before.waits_since);
            stood.waits_since = stood.waits_since.map(|now| before.unwrap_or(now));
        }
    }

    /// Keeps what an answer about `task`, or about every open task without one, `told`; what was last told of the rows it
    /// `left_out` stays, and is the answer. Any other row of those tasks is not open any more, so it is forgotten.
    pub(crate) fn keep(
        &self,
        task: Option<&TaskId>,
        told: &Rows,
        left_out: &BTreeSet<Subtask>,
    ) -> Rows {
        let mut file = self.0.lock().whole();
        let before = file
            .state()
            .iter()
            .filter(|(row, _)| left_out.contains(row));
        let before: Rows = before
            .map(|(row, stood)| (row.clone(), stood.clone()))
            .collect();
        let elsewhere = file
            .state()
            .iter()
            .filter(|(row, _)| task.is_some_and(|task| row.task != *task));
        let mut kept: Rows = elsewhere
            .map(|(row, stood)| (row.clone(), stood.clone()))
            .collect();
        kept.extend(before.clone());
        // The time a row used moves with the clock, so it is not known later.
        kept.extend(told.iter().map(|(row, stood)| {
            let untimed = Standing {
                time: None,
                ..stood.clone()
            };
            (row.clone(), untimed)
        }));
        if let Err(error) = file.save(&kept) {
            tracing::warn!(%error, "co_watch::stages: how far the rows are is not kept");
        }
        before
    }
}
