//! Which login a read runs on. GitHub counts the calls of the company's App apart from those of the login `gh` holds,
//! so a read of an account the App is installed on runs as the App. The query says which login it needs.

use crate::github::{
    Result,
    api::Api,
};

/// The App's tokens that only read.
pub trait ReadTokens: Send + Sync {
    /// A token that reads the repositories of `account`; none where the App reads none of them.
    fn token(&self, account: &str) -> Option<String>;

    /// Whether the repositories of `account` may be copied whole: those that the App reads, and in a company without an App
    /// each that is asked for.
    fn copies(&self, account: &str) -> bool {
        self.token(account).is_some()
    }
}

/// Who may read a query's whole answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reader {
    /// The App, where it is installed.
    App,
    /// The login `gh` holds alone.
    Holder,
}

/// The App on one account, with its token.
pub(crate) struct AppLogin {
    pub(crate) account: String,
    pub(crate) token: String,
}

/// The calls of one read: as the App on `account`, where it is installed there, else on the login `gh` holds.
pub(crate) struct Calls<'a> {
    pub(crate) api: &'a Api,
    pub(crate) account: Option<&'a str>,
}

impl Calls<'_> {
    /// What `ask` answers as the App or, without one, on the login `gh` holds. That login is asked too for what GitHub
    /// does not show the App, and, of an `Api` with a reserve, once the App's limit is used up. Any other refusal of
    /// the App's stands: a query it may not read is one for [`Reader::Holder`].
    pub(crate) fn ask<T>(
        &self,
        ask: impl Fn(Option<&AppLogin>) -> Result<T>,
    ) -> Result<T> {
        let Some(app) = self.account.and_then(|account| self.api.app(account)) else {
            return ask(None);
        };
        match ask(Some(&app)) {
            Err(error) if error.hidden() || (self.api.reserve && error.limited()) => {
                ask(None)
            }
            answered => answered,
        }
    }
}
