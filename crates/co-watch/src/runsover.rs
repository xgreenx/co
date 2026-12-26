//! The runs that rows and parked asks wait for: each one that is over is recorded in the task whose plan names it, and
//! returns the asks parked until it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use co_core::RunOver;
use co_messages::messages::mailroom::MailroomError;
use co_messages::messages::room::Room;
use co_run::{Runs, RunsError};
use co_store::settings::Settings;
use co_store::store::Store;
use co_store::task::{LoadError, Tasks as _};
use co_store::{Need, Needed, Stands, What};
use jiff::Timestamp;
use thiserror::Error;

use crate::awaited::Awaited as _;
use crate::duty::{Duty, STORE_REST, Tell};

/// How long after a pass the next one looks: a plan that names a run which is over, and a run whose process died, change
/// no file of the queue.
const EVERY: Duration = Duration::from_secs(300);

/// Why a pass did not end.
#[derive(Debug, Error)]
pub enum RunsOverError {
    /// A task or its plan does not read.
    #[error(transparent)]
    Task(#[from] LoadError),
    /// The return of a parked ask did not log.
    #[error(transparent)]
    Log(#[from] MailroomError),
}

/// The duty that looks in the machine's queue for the runs that open plans name and that asks are parked until.
pub struct RunsOver {
    /// The queue.
    pub runs: Runs,
    /// The store, whose plans it reads and whose logs it writes.
    pub store: Arc<Store>,
    /// The company's messages, whose asks may be parked until a run.
    pub room: Arc<Room>,
    /// The company's routes, as each write to a task takes them.
    pub settings: Settings,
}

impl RunsOver {
    /// Each run that an open plan names and no log has as over, with the first task that names it.
    fn awaited(&self) -> Result<BTreeMap<u64, String>, LoadError> {
        let mut awaited = self.store.awaited(|what| match what {
            What::Run(run) => Some(run),
            _ => None,
        })?;
        let tasks = self.store.tasks()?.tasks;
        awaited.retain(|run, _| tasks.iter().all(|task| !task.runs_over.contains(run)));
        Ok(awaited)
    }

    /// Whether run `id` is over: one that the queue does not hold, or no more, is, since nothing would ever tell of its
    /// end. One whose files do not read is not yet, and the next pass asks again.
    fn over(&self, id: u64) -> bool {
        match self.runs.one(id) {
            Ok(seen) => !seen.state.open(),
            Err(RunsError::Unknown(_)) => true,
            Err(error) => {
                tracing::warn!(id, %error, "co_watch::runsover::RunsOver::over: a run that is waited for does not read");
                false
            }
        }
    }
}

impl Duty for RunsOver {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "runs-over";

    type Told = ();
    type Error = RunsOverError;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.runs.folder().to_owned()]
    }

    fn pass(&mut self, (): &mut (), now: Timestamp) -> Result<Vec<Tell>, RunsOverError> {
        let parked: Vec<Need> = self.room.read(|mailroom| mailroom.needs().cloned().collect());
        let over = |need: &Need| matches!(need.what, What::Run(run) if self.over(run));
        let ended = parked.into_iter().filter(over).map(|need| Needed {
            need,
            stands: Stands::Done,
        });
        self.room.meet(&ended.collect::<Vec<_>>(), now.into())?;
        for (run, task) in self.awaited()? {
            if self.over(run) {
                self.store
                    .came(&task, RunOver { run }.into(), &self.settings.now().config.routing)?;
            }
        }
        Ok(Vec::new())
    }
}
