//! What the members' sessions tell of their steps.

use std::{
    env,
    sync::Arc,
};

use co_core::{
    Refusal,
    SystemClock,
};
use co_memory::finder::{
    Finder,
    LookPrograms,
    Looks,
    LooksAt,
    Purse,
    Switch,
    fit::Weighed,
};

use co_usage::Jobs;

use super::Handlers;
use crate::cmd::daemon::{
    common::Common,
    fits::Fits,
    memory::MemorySteps,
};

impl Common<'_> {
    /// What finds the memories for a step. It reads `[looks]` of `memory.toml` at each, so that what turns on there holds at once.
    fn finder(&self) -> Result<Arc<dyn Finder>, Refusal> {
        let program = env::current_exe().map_err(|error| {
            Refusal::new(format!("co daemon: this binary's path: {error}"))
        })?;
        let (home, id) = (&self.daemon.home, &self.daemon.id);
        let state = home.state_dir(id);
        Ok(Arc::new(Fits {
            nearby: Arc::clone(&self.nearby),
            program,
            jobs: Jobs::of(&home.members_dir(id), &state),
            purse: Purse::at(state.join(Purse::FILE)),
            weighed: Weighed::default(),
            clock: SystemClock,
        }))
    }

    /// The handler of the steps and of their switch.
    pub fn memory(&self) -> Result<Handlers, Refusal> {
        let home = self.daemon.home.clone();
        let switch = Arc::new(Switch::of(&home, &self.daemon.id));
        let running = LookPrograms::below(&home.state_dir(&self.daemon.id));
        let looks = Looks::start(LooksAt {
            finder: self.finder()?,
            home: home.clone(),
            switch: Arc::clone(&switch),
            within: LooksAt::WITHIN,
            running,
        });
        let looks = looks.map_err(|error| {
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
            board: self.board.clone(),
            home,
            clock: SystemClock,
        })])
    }
}
