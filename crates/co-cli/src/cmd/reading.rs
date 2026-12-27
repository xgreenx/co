//! The App's reading tokens for `co`'s own reads of GitHub.

use std::{
    path::PathBuf,
    sync::Arc,
};

use co_command::ghapp::{
    Age,
    AppConfig,
    Elsewhere,
    Mint,
};
use co_core::{
    Build,
    Live,
};
use co_github::{
    Gh,
    MainRow,
    ReadTokens,
};
use co_watch::{
    ownlogin::Refused,
    watched::WatchedRows,
};

/// The tokens of the App `app.toml` of this build names, read at each ask; none in a company without an App.
pub struct AppReads {
    /// The build whose `app.toml` it is.
    pub build: Build,
    /// What gives them.
    pub app: Arc<dyn Mint + Send + Sync>,
    /// Where each account goes that a token was refused for.
    pub refused: Refused,
}

impl AppReads {
    /// GitHub through the program `gh`, read as the App where it is installed, a head counting as tested by the jobs
    /// that `runs.toml` names.
    pub(crate) fn github(self, gh: PathBuf) -> Gh {
        let mains = MainRow::all(&self.build)
            .inspect_err(|error| tracing::error!(%error, "co: GitHub's rules alone say which checks test a change"))
            .unwrap_or_default();
        Gh::new(gh)
            .testing_by(move || mains.clone())
            .reading_with(self)
    }

    /// The same for a daemon, whose heads count as tested by the jobs that `watched` names at each look.
    pub fn github_as_it_runs(self, gh: PathBuf, watched: Live<WatchedRows>) -> Gh {
        Gh::new(gh)
            .testing_by(move || watched.now().mains.clone())
            .reading_with(self)
    }
}

impl ReadTokens for AppReads {
    fn token(&self, account: &str) -> Option<String> {
        if !AppConfig::named(&self.build) {
            return None;
        }
        self.app
            .reads(account, Age::Kept, Elsewhere::Nothing)
            .unwrap_or_else(|error| {
                self.refused.note(account, &error);
                None
            })
    }

    fn copies(&self, account: &str) -> bool {
        !AppConfig::named(&self.build) || self.token(account).is_some()
    }
}
