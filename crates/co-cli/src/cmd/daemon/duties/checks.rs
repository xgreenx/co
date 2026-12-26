use std::sync::Arc;

use co_core::{Build, Env, Refusal, System};
use co_watch::checks::{Checks, OwnChecks, OwnCosts, TestsOf};

use super::Starting;
use crate::cmd::daemon::BUILD;
use crate::cmd::daemon::common::Common;
use crate::cmd::hook::repaired::ShellToml;

impl Starting<'_> {
    /// Starts [`Checks`], where the settings name one.
    pub(crate) fn checks(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, docker_heard, ..
        } = self.common;
        let build = Build::at(daemon.main.join(BUILD));
        if !daemon.parts.checks.is_empty() {
            let shell = self.starts.part(
                "no container of a closed task is removed",
                ShellToml::of(&build).map(Some),
            );
            let tests = TestsOf {
                home: daemon.home.clone(),
                store: Arc::clone(daemon.store.reading()),
                labels: shell.and_then(|shell| shell.container),
            };
            let checks = Checks::new(
                daemon.parts.checks.clone(),
                daemon.main.clone(),
                System::default(),
                Env::current(),
                OwnChecks {
                    tests,
                    costs: Box::new(OwnCosts),
                    github: daemon.github(),
                },
            );
            let checks = checks.hearing(docker_heard.clone());
            self.start(checks)?;
        }
        Ok(())
    }
}
