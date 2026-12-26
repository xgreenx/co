use std::sync::Arc;
use std::time::Duration;

use co_core::Refusal;
use co_core::company::REPOSITORY;
use co_watch::followmain::FollowMain;
use co_watch::ownmerges::OwnMerges;

use super::Starting;
use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::serves::Serves;
use crate::cmd::settings::follow::MainCheckout;
use crate::cmd::update::BUILDS;
use crate::cmd::update::proofs::Proofs;
use crate::cmd::update::version::Trials;

/// How long after a push its merge may take to stand in the log of messages.
const LOGGED: Duration = Duration::from_secs(60);

impl Starting<'_> {
    /// Starts what has the main checkout follow main, where `version.toml` asks for it; a copy of the store has none.
    pub fn follow_main(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            room,
            staff,
            github,
            main_heard,
            ..
        } = self.common;
        if daemon.serves != Serves::Company || !Trials::of(&daemon.build)?.follow {
            return Ok(());
        }
        let checkout = MainCheckout {
            repository: REPOSITORY.to_string(),
            folder: daemon.main.clone(),
            home: daemon.home.clone(),
            comes: OwnMerges {
                repo: REPOSITORY.parse().map_err(Refusal::of)?,
                github: Arc::clone(github),
                room: Arc::clone(room),
                reviewed: daemon.looks(room, github, staff.clone()),
                patience: LOGGED,
            },
            versions: Proofs::folder_in(&daemon.home.work().join(BUILDS)),
        };
        self.start(FollowMain::of(checkout, main_heard.clone()))
    }
}
