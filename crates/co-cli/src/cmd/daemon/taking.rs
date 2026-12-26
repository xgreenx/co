//! `settings.take`: the daemon goes by the settings that stand, as it runs.

use co_core::daemon::Serves;
use co_core::{Build, Refusal};
use co_store::settings::{Settings, SettingsSet};
use co_watch::calls::CallNews;

use crate::cmd::update::{TakeSettingsRoute, Took};

/// Takes them, for every part of the daemon at once.
pub struct Taking {
    /// Where they stand.
    pub build: Build,
    /// What each part goes by.
    pub settings: Settings,
    /// Wakes the calls of reviewers: another route may ask for other reviews.
    pub calls: CallNews,
}

impl Serves for Taking {
    type Route = TakeSettingsRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Took, Refusal> {
        let writer = |set: &SettingsSet| set.config.approvals.writer.clone();
        let set = SettingsSet::of(&self.build);
        // The store is open for the writer that the daemon started with.
        if set
            .as_ref()
            .is_ok_and(|set| writer(set) != writer(&self.settings.now()))
        {
            return Ok(Took::NeedsStart);
        }
        match set.and_then(|set| self.settings.take(set)) {
            Ok(files) if files.is_empty() => Ok(Took::Nothing),
            Ok(files) => {
                tracing::info!(
                    files = files.join(", "),
                    "co daemon: goes by the settings as they stand now"
                );
                self.calls.all();
                Ok(Took::These(files.into_iter().map(str::to_owned).collect()))
            }
            Err(error) => {
                tracing::error!(%error, "co daemon: goes on by the settings it took before");
                Ok(Took::Refused(error.to_string()))
            }
        }
    }
}
