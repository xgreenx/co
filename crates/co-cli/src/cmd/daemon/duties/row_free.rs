use std::sync::Arc;

use co_core::{
    Refusal,
    System,
    SystemClock,
};
use co_watch::rowfree::Rowfree;

use super::Starting;
use crate::cmd::{
    daemon::{
        common::Common,
        present::AtLimits,
    },
    msg::ring::Machine,
};

impl Starting<'_> {
    /// Starts [`Rowfree`].
    pub(crate) fn row_free(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = self.common;
        let rowfree = Rowfree {
            store: Arc::clone(daemon.store.reading()),
            sends: self.duties.sends.clone(),
            attendance: AtLimits {
                present: self.present()?,
                machine: Machine::of(
                    daemon.home.clone(),
                    Arc::clone(staff),
                    Arc::new(SystemClock),
                ),
            },
            gives: daemon.looks(room, &daemon.github(), Arc::clone(staff) as _),
            runs: self.queue()?,
            work: daemon.home.work(),
            home: daemon.home.clone(),
            runner: Arc::new(System::default()),
            co: daemon.home.co(),
        };
        self.start(rowfree)
    }
}
