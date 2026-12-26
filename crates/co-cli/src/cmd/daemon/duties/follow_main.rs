use std::sync::Arc;

use co_core::Refusal;
use co_core::company::REPOSITORY;
use co_watch::followmain::FollowMain;
use co_watch::ownmerges::OwnMerges;

use super::Starting;
use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::serves::Serves;
use crate::cmd::settings::follow::MainCheckout;
use crate::cmd::settings::staff::RollCall;
use crate::cmd::update::BUILDS;
use crate::cmd::update::proofs::Proofs;
use crate::cmd::update::version::Trials;

impl Starting<'_> {
    /// Starts what has the main checkout follow main, where `version.toml` asks for it; a copy of the store has none.
    pub(crate) fn follow_main(&mut self) -> Result<(), Refusal> {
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
                reviewed: daemon.looks(room, github, staff.clone()),
            },
            versions: Proofs::folder_in(&daemon.home.work().join(BUILDS)),
            staff: Arc::clone(&daemon.store) as Arc<dyn RollCall + Send + Sync>,
        };
        self.start(FollowMain::of(checkout, main_heard.clone()))
    }
}
