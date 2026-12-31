//! What team leads send the coworkers whose requests are reviewed, which the company's daemon alone posts.

use std::sync::Arc;

use co_core::Env;
use co_messages::answer::Served;

use super::Handlers;
use crate::cmd::{
    company::{
        LetsIn,
        Replies,
        ReplyRoute,
        TheirsRoute,
    },
    daemon::common::Common,
};

impl Common<'_> {
    /// The handlers of what the leads send and of the requests that they let in; none for a daemon over a copy of the store.
    pub fn replies(&self) -> Handlers {
        let daemon = self.daemon;
        let Some(replying) = daemon.replying() else {
            return Vec::new();
        };
        let replies = Replies {
            replying: Arc::new(replying),
            build: daemon.build.clone(),
            home: daemon.home.clone(),
            env: Env::current(),
        };
        let lets_in = LetsIn {
            theirs: daemon.theirs(&self.room, &self.staff),
            github: Arc::clone(&self.github),
        };
        vec![
            Arc::new(Served::<ReplyRoute, _>::of(replies, self.identify.clone())),
            Arc::new(Served::<TheirsRoute, _>::of(lets_in, self.identify.clone())),
        ]
    }
}
