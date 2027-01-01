use std::sync::Arc;

use co_core::{
    Env,
    Refusal,
};
use co_usage::Jobs;
use co_watch::designasks::{
    self,
    DesignAsks,
};

use super::Starting;
use crate::cmd::{
    company::shape::LookTurns,
    daemon::{
        common::Common,
        designs::FreshAsks,
        serves::Serves,
    },
};

impl Starting<'_> {
    /// Starts [`DesignAsks`], for the company's daemon alone: each question is paid for.
    pub(crate) fn design_asks(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            board,
            calls,
            ..
        } = self.common;
        if daemon.serves != Serves::Company {
            return Ok(());
        }
        let home = &daemon.home;
        let asks = FreshAsks {
            store: Arc::clone(&daemon.store),
            settings: daemon.settings.clone(),
            github: daemon.github(),
            copies: Arc::clone(&daemon.linter.copies),
            jobs: Jobs::of(&home.members_dir(&daemon.id), &home.state_dir(&daemon.id)),
            turns: LookTurns::of(&home.members_dir(&daemon.id)),
            main: daemon.main.clone(),
            home: home.clone(),
            env: Env::current(),
        };
        self.start(DesignAsks {
            board: board.clone(),
            news: calls.clone(),
            asks: Arc::new(asks),
            work: designasks::Work::default(),
        })
    }
}
