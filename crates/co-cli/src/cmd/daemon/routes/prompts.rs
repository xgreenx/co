//! What a member's session waits for and is told between its turns.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::Build;
use co_messages::{
    answer::Served,
    envelope::{
        HeldRoute,
        PostRoute,
        PromptRoute,
        StandsRoute,
        WaitRoute,
    },
    msg::{
        decisions::{
            DecisionsRoute,
            StoreDecisions,
        },
        due::Ringing,
        held::HoldNotices,
        prompt::Prompting,
        stands::Standing,
        wait::{
            LOOK,
            Wait,
        },
    },
};

use super::Handlers;
use crate::cmd::{
    daemon::{
        Daemon,
        common::Common,
    },
    env_file::StartLines,
    shims::Checkout,
};

impl Common<'_> {
    /// The handlers of a session's wait, its start, its prompts, the stops that hold and the ringer.
    pub fn prompts(&self) -> Handlers {
        let Daemon { store, .. } = self.daemon;
        let identify = &self.identify;
        let wait = Wait::new(
            self.room.clone(),
            self.hearing.clone(),
            Arc::clone(&self.deliveries),
            self.clock.clone(),
            LOOK,
        );
        let decisions = Arc::new(StoreDecisions::of(
            Arc::clone(self.daemon.store.reading()),
            self.staff.clone(),
            self.daemon.build.clone(),
            self.room.clone(),
            self.clock.clone(),
        ));
        let prompting = Prompting {
            room: self.room.clone(),
            staff: self.staff.clone(),
            hearing: self.hearing.clone(),
            deliveries: Arc::clone(&self.deliveries),
            begun: self.begun.clone(),
            decisions: decisions.clone(),
            starts: self.runs.clone(),
            stamps: Arc::clone(&self.daemon.stamps),
            files: self.files(),
            clock: self.clock.clone(),
        };
        let standing = Standing {
            store: Arc::clone(store.reading()),
            stops: self.hearing.clone(),
        };
        let held = HoldNotices {
            room: self.room.clone(),
            staff: self.staff.clone(),
            store: Arc::clone(store.reading()),
            present: self.hearing.clone(),
            rows: Arc::new(self.daemon.looks(
                &self.room,
                &self.github,
                Arc::clone(&self.staff) as _,
            )),
            clock: self.clock.clone(),
            turn: Mutex::new(()),
        };
        let ringing = Ringing {
            room: self.room.clone(),
            staff: self.staff.clone(),
            clock: self.clock.clone(),
        };
        let lines = StartLines {
            home: self.daemon.home.clone(),
            checkout: Checkout(self.daemon.main.clone()),
            state: self.daemon.home.state_dir(&self.daemon.id),
            build: Build::at(self.daemon.main.join("build")),
        };
        vec![
            Arc::new(ringing),
            Arc::new(lines),
            Arc::new(Served::<WaitRoute, _>::of(wait, identify.clone())),
            Arc::new(Served::<PromptRoute, _>::of(
                prompting.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<PostRoute, _>::of(prompting, identify.clone())),
            Arc::new(Served::<DecisionsRoute, _>::of(decisions, identify.clone())),
            Arc::new(Served::<StandsRoute, _>::of(standing, identify.clone())),
            Arc::new(Served::<HeldRoute, _>::of(held, identify.clone())),
        ]
    }
}
