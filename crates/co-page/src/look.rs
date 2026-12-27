//! `page.look`: how the owner's page draws and names the company.

use std::collections::BTreeMap;

use co_core::{
    Build,
    Refusal,
    daemon::{
        Route,
        Serves,
    },
};
use co_shown::PageLook;
use co_store::called::called;
use serde::{
    Deserialize,
    Serialize,
};

/// `page.look`: the creature, the emblem and the name of each role, and the name of each orbit.
pub struct LookRoute;

impl Route for LookRoute {
    const NAME: &'static str = "page.look";
    type Ask = ();
    type Answer = Look;
    const WRITES: bool = false;
}

/// How the page draws the company, and what it calls the roles: every other answer holds a role's key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// What `page.toml` says.
    #[serde(flatten)]
    pub drawn: PageLook,
    /// What a role is called, by its key; none where that is the key.
    pub names: BTreeMap<String, String>,
}

/// The `page.look` route's handler.
pub struct Looks {
    /// The settings, read at each ask.
    pub build: Build,
}

impl Serves for Looks {
    type Route = LookRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Look, Refusal> {
        let drawn = PageLook::of(&self.build)?;
        let roles = self.build.role_settings()?.into_keys();
        let named = roles.map(|key| (called(&key).to_string(), key));
        let names = named
            .filter(|(name, key)| name != key)
            .map(|(name, key)| (key, name));
        Ok(Look {
            drawn,
            names: names.collect(),
        })
    }
}
