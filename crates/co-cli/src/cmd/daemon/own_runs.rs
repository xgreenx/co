//! The members' runs that wait or go on, for the answers a turn's end asks for.

use std::{
    collections::BTreeMap,
    sync::Mutex,
};

use co_core::{
    Home,
    Refusal,
    Whole as _,
};
use co_run::{
    Over,
    Queued,
    Runs,
};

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

    /// What the runs that wait or go on are for, by their owner's name, as [`Runs::queued`] tells it.
    pub fn queued(&self) -> Result<BTreeMap<String, Queued>, Refusal> {
        Runs::home(&self.home)
            .and_then(|runs| runs.queued(&mut self.over.lock().whole()))
            .map_err(|error| Refusal::new(format!("the runs do not read: {error}")))
    }
}
