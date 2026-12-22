//! The store link duty: tells the manager and a team lead when git no longer holds the task store's work tree, once
//! per loss. Every write fails from then on, so the members hear it from the daemon and not from their own refusals.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use co_core::{MANAGER, TEAM_LEAD};
use co_messages::messages::record::Wake;
use co_store::store::{Store, StoreError};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::duty::{Duty, Tell};

/// How long after a pass the next one looks, where no change of a followed folder brings it sooner.
const EVERY: Duration = Duration::from_secs(300);

/// The store link duty over `store`.
pub struct StoreLink {
    /// The company's store.
    pub store: Arc<Store>,
}

/// What the store link duty keeps between passes.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StoreLinkTold {
    /// Whether the last pass found the link gone.
    #[serde(default)]
    pub gone: bool,
}

impl Duty for StoreLink {
    const NAME: &'static str = "store-link";

    type Told = StoreLinkTold;
    type Error = StoreError;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn follows(&self) -> Vec<PathBuf> {
        self.store.link_folders().unwrap_or_else(|error| {
            tracing::warn!(%error, "the store's link to git is followed by no folder");
            Vec::new()
        })
    }

    fn pass(&mut self, told: &mut StoreLinkTold, _: Timestamp) -> Result<Vec<Tell>, StoreError> {
        let Err(error) = self.store.linked() else {
            told.gone = false;
            return Ok(Vec::new());
        };
        if told.gone {
            return Ok(Vec::new());
        }
        told.gone = true;
        let text = format!(
            "**The task store's link to git is gone, so no write lands: {error}.** Nothing committed is lost. Bring it \
             back by build/task-folder.md, \"A lost link\", and find what removed it."
        );
        Ok([MANAGER, TEAM_LEAD]
            .map(|address| Tell::notice(address, &text, Wake::Now))
            .into())
    }
}
