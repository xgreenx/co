use std::sync::Arc;

use co_core::Refusal;
use co_watch::storelink::StoreLink;

use super::Starting;
use crate::cmd::daemon::common::Common;

impl Starting<'_> {
    /// Starts [`StoreLink`].
    pub(crate) fn store_link(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let store = daemon.store.clone();
        self.start(StoreLink {
            store: Arc::clone(store.reading()),
        })
    }
}
