//! `second-look.toml`: who reads a request again after a push.

use co_core::{
    Build,
    ConfigError,
    Globs,
};
use serde::Deserialize;

/// Who reads a request again after a push that changes it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SecondLook {
    /// Whether every reviewer does, whatever the files that their approves name.
    pub enforce_reviews: bool,
    /// The files whose change every reviewer reads all the same.
    pub all_read: Globs,
}

/// Every reviewer reads it again.
impl Default for SecondLook {
    fn default() -> SecondLook {
        SecondLook {
            enforce_reviews: true,
            all_read: Globs::default(),
        }
    }
}

impl SecondLook {
    /// The file's name.
    pub const FILE: &str = "second-look.toml";

    /// What `build` says; its default without the file.
    pub fn of(build: &Build) -> Result<SecondLook, ConfigError> {
        Ok(build.read_if_there(SecondLook::FILE)?.unwrap_or_default())
    }
}
