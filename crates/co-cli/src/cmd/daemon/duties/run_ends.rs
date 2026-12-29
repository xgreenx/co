use std::sync::Arc;

use co_core::{
    Refusal,
    System,
};
use co_run::Runs as Queue;
use co_watch::{
    hostedends::HostedEnds,
    leftbranches::LeftBranches,
    leftcopies::LeftCopies,
    runends::RunEnds,
    runsover::RunsOver,
};

use super::Starting;
use crate::cmd::{
    daemon::common::Common,
    update::{
        BUILDS,
        version::Way,
    },
};

impl Starting<'_> {
    /// Starts [`RunsOver`], [`LeftBranches`], [`LeftCopies`], [`HostedEnds`] and [`RunEnds`].
    pub(crate) fn run_ends(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            hosted_heard,
            ..
        } = self.common;
        let runs = Queue::home(&daemon.home).map(Some);
        if let Some(runs) =
            self.starts
                .part("run_ends", "no member is told how its run ended", runs)
        {
            let staff = Arc::clone(staff);
            let over = RunsOver {
                runs: runs.clone(),
                store: daemon.store.clone(),
                room: Arc::clone(room),
                settings: daemon.settings.clone(),
            };
            self.start(over)?;
            self.start(LeftBranches {
                build: daemon.build.clone(),
                runs: runs.clone(),
                runner: Arc::new(System::default()),
            })?;
            self.start(LeftCopies {
                build: daemon.build.clone(),
                runs: runs.clone(),
                beside: Way::kept_builds(&daemon.home.work().join(BUILDS)).into(),
            })?;
            if let Some(heard) = hosted_heard {
                self.start(HostedEnds {
                    github: daemon.github(),
                    build: daemon.build.clone(),
                    runs: runs.clone(),
                    heard: heard.clone(),
                })?;
            }
            let room = Arc::clone(room);
            self.start(RunEnds {
                runs,
                build: daemon.build.clone(),
                staff,
                room,
                due: None,
            })?;
        }
        Ok(())
    }
}
