//! The runs of a member that wait or go on, for the answers a turn's end asks for.

use std::{
    collections::BTreeSet,
    sync::Mutex,
};

use co_core::{
    Home,
    Refusal,
    TaskId,
    Whole as _,
};
use co_run::{
    Over,
    Runs,
};
use co_store::roster::Member;

/// This machine's queue. It keeps which runs are over, since most of the folder's are and each turn's end asks.
pub struct OwnRuns {
    home: Home,
    over: Mutex<Over>,
}

impl OwnRuns {
    /// The queue in the folder of runs that `home` names.
    pub fn of(home: Home) -> OwnRuns {
        OwnRuns {
            home,
            over: Mutex::default(),
        }
    }

    /// The tasks for which a run of `member` waits or goes on; none among them for a run that names no task.
    pub fn queued(&self, member: &Member) -> Result<BTreeSet<Option<TaskId>>, Refusal> {
        Runs::home(&self.home)
            .and_then(|runs| runs.queued(&member.name, &mut self.over.lock().whole()))
            .map_err(|error| Refusal::new(format!("the runs do not read: {error}")))
    }
}
