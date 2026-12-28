use std::sync::Arc;

use co_core::{
    Build,
    Refusal,
};
use co_watch::unreleased::Trials;

use super::Starting;
use crate::cmd::daemon::{
    BUILD,
    common::Common,
};

impl Starting<'_> {
    /// Starts [`Trials`].
    pub(crate) fn trials(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        self.start(Trials {
            build: Build::at(daemon.main.join(BUILD)),
            store: Arc::clone(daemon.store.reading()),
        })
    }
}
