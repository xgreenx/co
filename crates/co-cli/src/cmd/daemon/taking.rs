//! `settings.take`: the daemon goes by the settings that stand, as it runs.

use co_core::{
    Build,
    Refusal,
    daemon::Serves,
};
use co_store::settings::{
    Settings,
    SettingsSet,
};
use co_watch::{
    calls::CallNews,
    watched::{
        LiveRows,
        TookRows,
        WatchedRows,
    },
};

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
    /// What the watches of workflow runs and main branches go by.
    pub watched: LiveRows,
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
        // Both are read before either is taken: a file that does not read leaves all as it was.
        let taken = WatchedRows::of(&self.build)
            .and_then(|rows| Ok((self.settings.take(set?)?, self.watched.take(rows))));
        match taken {
            Ok((_, TookRows::NeedsStart)) => Ok(Took::NeedsStart),
            Ok((files, TookRows::Same)) if files.is_empty() => Ok(Took::Nothing),
            Ok((mut files, rows)) => {
                if rows == TookRows::New {
                    files.push(WatchedRows::FILE);
                }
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
