//! What the members' sessions tell of their steps.

use std::sync::Arc;

use co_core::SystemClock;
use co_memory::finder::Switch;

use super::Handlers;
use crate::cmd::daemon::{
    common::Common,
    memory::MemorySteps,
};

impl Common<'_> {
    /// The handler of the steps and of their switch. No finder is built in yet, so nothing is looked for.
    pub fn memory(&self) -> Handlers {
        let home = self.daemon.home.clone();
        vec![Arc::new(MemorySteps {
            looks: None,
            switch: Arc::new(Switch::of(&home, &self.daemon.id)),
            store: Arc::clone(self.daemon.store.reading()),
            staff: self.staff.clone(),
            identify: self.identify.clone(),
            home,
            clock: SystemClock,
        })]
    }
}
