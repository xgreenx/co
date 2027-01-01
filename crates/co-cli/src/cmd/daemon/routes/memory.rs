//! What the members' sessions tell of their steps.

use std::sync::Arc;

use co_core::{
    Refusal,
    SystemClock,
};
use co_memory::finder::{
    Finder,
    LookPrograms,
    Looks,
    LooksAt,
    Switch,
};

use super::Handlers;
use crate::cmd::daemon::{
    common::Common,
    memory::MemorySteps,
};

impl Common<'_> {
    /// What finds the memories for a step. No finder is built in yet, so nothing is looked for.
    fn finder(&self) -> Option<Arc<dyn Finder>> {
        None
    }

    /// The handler of the steps and of their switch.
    pub fn memory(&self) -> Result<Handlers, Refusal> {
        let home = self.daemon.home.clone();
        let switch = Arc::new(Switch::of(&home, &self.daemon.id));
        let running = LookPrograms::below(&home.state_dir(&self.daemon.id));
        let looks = self.finder().map(|finder| {
            Looks::start(LooksAt {
                finder,
                home: home.clone(),
                switch: Arc::clone(&switch),
                within: LooksAt::WITHIN,
                running,
            })
        });
        let looks = looks.transpose().map_err(|error| {
            Refusal::new(format!(
                "co daemon: the looks for memories do not start: {error}"
            ))
        })?;
        Ok(vec![Arc::new(MemorySteps {
            looks,
            switch,
            store: Arc::clone(self.daemon.store.reading()),
            staff: self.staff.clone(),
            identify: self.identify.clone(),
            home,
            clock: SystemClock,
            nearby: Arc::clone(&self.nearby),
        })])
    }
}
