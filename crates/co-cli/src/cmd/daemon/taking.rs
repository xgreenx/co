//! `settings.take`: the daemon goes by the settings that stand, as it runs.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    Build,
    Refusal,
    daemon::Serves,
};
use co_store::settings::{
    Settings,
    SettingsSet,
};
use co_watch::prs::HearsSettings;

use super::parts::Parts;
use crate::cmd::update::{
    TakeSettingsRoute,
    Took,
};

/// Takes them, for every part of the daemon at once.
pub struct Taking {
    /// Where they stand.
    pub build: Build,
    /// What each part goes by.
    pub settings: Settings,
    /// What the parts with a file of their own go by.
    pub parts: Arc<Parts>,
    /// What goes by them beside a read of its own: another route may ask for other reviews.
    pub hearers: Vec<Arc<dyn HearsSettings>>,
}

impl Taking {
    /// Goes by the files that stand. All are read before one is taken: a file that does not read leaves all as it was.
    fn take(&self) -> Result<Took, Refusal> {
        let set = SettingsSet::of(&self.build)?;
        let writer = |set: &SettingsSet| set.config.approvals.writer.clone();
        // The store is open for the writer that the daemon started with.
        if writer(&set) != writer(&self.settings.now()) {
            return Ok(Took::NeedsStart);
        }
        let ready = self.parts.ready()?;
        if self.parts.needs_start(&ready) {
            return Ok(Took::NeedsStart);
        }
        let mut files = BTreeSet::from_iter(self.settings.take(set)?);
        files.extend(self.parts.take(ready));
        if files.is_empty() {
            return Ok(Took::Nothing);
        }
        let files: Vec<String> = files.into_iter().map(str::to_owned).collect();
        tracing::info!(
            files = files.join(", "),
            "co daemon: goes by the settings as they stand now"
        );
        for hearer in &self.hearers {
            hearer.settings_moved();
        }
        Ok(Took::These(files))
    }
}

impl Serves for Taking {
    type Route = TakeSettingsRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Took, Refusal> {
        Ok(self.take().unwrap_or_else(|error| {
            tracing::error!(%error, "co daemon: goes on by the settings it took before");
            Took::Refused(error.to_string())
        }))
    }
}
