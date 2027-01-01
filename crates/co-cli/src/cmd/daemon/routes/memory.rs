//! What the members' sessions tell of their steps.

use std::{
    env,
    sync::Arc,
};

use co_core::{
    Refusal,
    SystemClock,
};
use co_memory::{
    LooksToml,
    finder::{
        Finder,
        LookPrograms,
        Looks,
        LooksAt,
        Purse,
        Switch,
    },
};

use super::Handlers;
use crate::cmd::daemon::{
    common::Common,
    fits::Fits,
    memory::MemorySteps,
};

impl Common<'_> {
    /// What finds the memories for a step; none where `[looks]` of `memory.toml` turned no way on as the daemon began, or did not read:
    /// the daemon serves without it.
    fn finder(&self) -> Result<Option<Arc<dyn Finder>>, Refusal> {
        let looks = LooksToml::of(&self.daemon.build).unwrap_or_else(|error| {
            tracing::warn!(%error, "co memory: no memory is looked for");
            LooksToml::default()
        });
        if looks.ways().is_empty() {
            return Ok(None);
        }
        let program = env::current_exe().map_err(|error| {
            Refusal::new(format!("co daemon: this binary's path: {error}"))
        })?;
        let state = self.daemon.home.state_dir(&self.daemon.id);
        Ok(Some(Arc::new(Fits {
            nearby: Arc::clone(&self.nearby),
            program,
            purse: Purse::at(state.join(Purse::FILE)),
            clock: SystemClock,
        })))
    }

    /// The handler of the steps and of their switch.
    pub fn memory(&self) -> Result<Handlers, Refusal> {
        let home = self.daemon.home.clone();
        let switch = Arc::new(Switch::of(&home, &self.daemon.id));
        let running = LookPrograms::below(&home.state_dir(&self.daemon.id));
        let looks = self.finder()?.map(|finder| {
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
        })])
    }
}
