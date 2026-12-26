use std::sync::Arc;

use co_core::{Refusal, System, SystemClock};
use co_run::Runs as Queue;
use co_watch::rowfree::Rowfree;

use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::present::{AtLimits, Present};
use crate::cmd::msg::ring::Machine;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Rowfree`].
    pub fn row_free(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, room, staff, ..
        } = self.common;
        let rowfree = Rowfree {
            store: Arc::clone(daemon.store.reading()),
            sends: self.duties.sends.clone(),
            attendance: AtLimits {
                present: Present(daemon.standings(room, daemon.limits()?)),
                machine: Machine::of(daemon.home.clone(), Arc::clone(staff), Arc::new(SystemClock)),
            },
            gives: daemon.looks(room, &daemon.github()),
            runs: Queue::home(&daemon.home).map_err(|error| Refusal::new(format!("co daemon: {error}")))?,
            work: daemon.home.work(),
            runner: Arc::new(System::default()),
            co: daemon.home.co(),
        };
        self.start(rowfree)
    }
}
