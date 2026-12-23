//! The App's reading tokens for `co`'s own reads of GitHub.

use co_command::ghapp::{Age, AppConfig, Mint};
use co_core::Build;
use co_github::ReadTokens;

/// The tokens of the App `app.toml` of this build names, read at each ask; none in a company without an App.
pub(crate) struct AppReads(pub(crate) Build);

impl ReadTokens for AppReads {
    fn token(&self, account: &str) -> Option<String> {
        AppConfig::named(&self.0)
            .then(|| self.0.reads(account, Age::Kept))
            .flatten()
    }
}
