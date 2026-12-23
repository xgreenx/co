//! The App's reading tokens for `co`'s own reads of GitHub.

use co_command::ghapp::{App, AppConfig, AppError};
use co_core::Build;
use co_github::ReadTokens;

/// The tokens of the App `app.toml` of this build names, read at each ask.
pub(crate) struct AppReads(pub(crate) Build);

impl ReadTokens for AppReads {
    /// None in a company without an App or its key, on an account it is not installed on, and, with a warning, where
    /// GitHub or the key refuses: the read then runs on the login `gh` holds.
    fn token(&self, account: &str) -> Option<String> {
        if !AppConfig::named(&self.0) {
            return None;
        }
        match AppConfig::load(&self.0).and_then(|config| App::new(config).reading(account)) {
            Ok(token) => Some(token),
            Err(AppError::NotInstalled { .. } | AppError::NoKey(_)) => None,
            Err(error) => {
                tracing::warn!(account, %error, "no reading token of the App; the read runs on the login gh holds");
                None
            }
        }
    }
}
