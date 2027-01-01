//! The store link duty: tells the manager and a team lead when git no longer holds the task store's work tree, or the
//! store's own repository is gone, once per loss. Every write fails from then on, so the members hear it from the
//! daemon and not from their own refusals. While the store stands, it keeps the checkout's note of the store's repository in a
//! file of its own.

use std::{
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_store::store::{
    ReadStore,
    StoreError,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    Tell,
};

/// How long after a pass the next one looks, where no change of a followed folder brings it sooner.
const EVERY: Duration = Duration::from_secs(300);

/// The store link duty over `store`.
pub struct StoreLink {
    /// The company's store.
    pub store: Arc<ReadStore>,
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
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;

    type Told = StoreLinkTold;
    type Error = StoreError;

    fn follows(&self) -> Vec<PathBuf> {
        self.store.link_folders().unwrap_or_else(|error| {
            tracing::warn!(%error, "the store's link to git is followed by no folder");
            Vec::new()
        })
    }

    fn pass(
        &mut self,
        told: &mut StoreLinkTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, StoreError> {
        let Err(error) = self.store.linked() else {
            told.gone = false;
            self.store.note_apart()?;
            return Ok(Vec::new());
        };
        if told.gone {
            return Ok(Vec::new());
        }
        told.gone = true;
        let text = match &error {
            StoreError::GoneWhole { .. } => {
                format!("**No write of a task lands: {error}.** Find what removed it.")
            }
            _ => format!(
                "**The task store's link to git is gone, so no write lands: {error}.** Nothing committed is lost. Bring it \
                 back by build/task-folder.md, \"A lost link\", and find what removed it."
            ),
        };
        Ok(Tell::leads(&text).into())
    }
}
