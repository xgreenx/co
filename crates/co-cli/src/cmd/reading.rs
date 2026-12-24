//! The App's reading tokens for `co`'s own reads of GitHub.

use std::path::PathBuf;

use co_command::ghapp::{Age, AppConfig, Mint};
use co_core::{Build, MainRow};
use co_github::{Gh, ReadTokens};

/// The tokens of the App `app.toml` of this build names, read at each ask; none in a company without an App.
pub(crate) struct AppReads(pub(crate) Build);

impl AppReads {
    /// GitHub through the program `gh`, read as the App where it is installed, a head counting as tested by the jobs
    /// that `runs.toml` names.
    pub(crate) fn github(self, gh: PathBuf) -> Gh {
        let mains = MainRow::all(&self.0)
            .inspect_err(|error| tracing::error!(%error, "co: GitHub's rules alone say which checks test a change"))
            .unwrap_or_default();
        Gh::new(gh).testing_by(mains).reading_with(self)
    }
}

impl ReadTokens for AppReads {
    fn token(&self, account: &str) -> Option<String> {
        AppConfig::named(&self.0)
            .then(|| self.0.reads(account, Age::Kept))
            .flatten()
    }
}
