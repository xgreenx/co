use std::sync::Arc;

use co_core::{
    Build,
    Env,
    Refusal,
    System,
};
use co_watch::checks::{
    Checks,
    OwnChecks,
    OwnCosts,
    TestsOf,
};

use super::Starting;
use crate::cmd::{
    daemon::{
        BUILD,
        common::Common,
    },
    hook::shelltoml::ShellToml,
};

impl Starting<'_> {
    /// Starts [`Checks`], where the settings name one.
    pub(crate) fn checks(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            docker_heard,
            ..
        } = self.common;
        let build = Build::at(daemon.main.join(BUILD));
        if !daemon.parts.checks.is_empty() {
            let tests = TestsOf {
                home: daemon.home.clone(),
                store: Arc::clone(daemon.store.reading()),
                labels: Box::new(move || Ok(ShellToml::of(&build)?.container)),
            };
            let checks = Checks::new(
                daemon.parts.checks.clone(),
                daemon.main.clone(),
                System::default(),
                Env::current(),
                OwnChecks {
                    tests,
                    costs: Box::new(OwnCosts::of(&daemon.home)),
                    github: daemon.github(),
                },
            );
            let checks = checks.hearing(docker_heard.clone());
            self.start(checks)?;
        }
        Ok(())
    }
}
