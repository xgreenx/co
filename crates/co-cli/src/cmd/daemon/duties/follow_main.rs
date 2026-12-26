use std::sync::Arc;

use co_core::{
    Refusal,
    company::REPOSITORY,
};
use co_watch::{
    followmain::FollowMain,
    ownmerges::OwnMerges,
};

use super::Starting;
use crate::cmd::{
    daemon::{
        common::Common,
        serves::Serves,
    },
    settings::{
        follow::MainCheckout,
        named::NewestMains,
        staff::RollCall,
    },
    update::{
        BUILDS,
        proofs::Proofs,
        version::Trials,
    },
};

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
            mains: NewestMains::of(daemon.home.state_dir(&daemon.id)),
        };
        self.start(FollowMain::of(checkout, main_heard.clone()))
    }
}
