use std::sync::Arc;

use co_core::{
    Build,
    Refusal,
};
use co_watch::cacheends::CacheEnds;

use super::Starting;
use crate::cmd::daemon::{
    BUILD,
    common::Common,
};

impl Starting<'_> {
    /// Starts [`CacheEnds`].
    pub(crate) fn cache_ends(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon, hearing, ..
        } = self.common;
        self.start(CacheEnds {
            chats: Arc::clone(hearing),
            store: Arc::clone(&daemon.store),
            home: daemon.home.clone(),
            id: daemon.id.clone(),
            build: Build::at(daemon.main.join(BUILD)),
            next: None,
        })
    }
}
