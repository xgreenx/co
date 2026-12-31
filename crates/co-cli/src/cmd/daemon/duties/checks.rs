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
    /// Starts [`Checks`], for those that the settings name.
    pub(crate) fn checks(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            docker_heard,
            ..
        } = self.common;
        let (main, home) = (daemon.main.clone(), daemon.home.clone());
        let id = daemon.id.clone();
        let store = Arc::clone(daemon.store.reading());
        let github = daemon.github();
        let docker = docker_heard.clone();
        self.start_live(&daemon.parts.checks, move |checks| {
            if checks.is_empty() {
                return None;
            }
            let build = Build::at(main.join(BUILD));
            let own = OwnChecks {
                tests: TestsOf {
                    home: home.clone(),
                    store: Arc::clone(&store),
                    labels: Box::new(move || Ok(ShellToml::of(&build)?.container)),
                },
                costs: Box::new(OwnCosts::of(&home, &id)),
                github: Arc::clone(&github) as _,
            };
            let checks = Checks::new(
                checks.clone(),
                main.clone(),
                System::default(),
                Env::current(),
                own,
            );
            Some(checks.hearing(docker.clone()))
        })
    }
}
