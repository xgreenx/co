//! The company this binary serves, compiled in from its settings file: no file, flag or variable changes them later.

use serde::{Deserialize, Deserializer};

include!(concat!(env!("OUT_DIR"), "/company.rs"));

/// The owner in approvals.toml, in routing.toml and as a blocker's addressee.
pub const OWNER_WORD: &str = "owner";

/// A stored role or owner, with [`OWNER_NAME_WORD`] read as [`OWNER_WORD`].
pub(crate) fn read_role_or_owner<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let word = String::deserialize(from)?;
    Ok(match word == OWNER_NAME_WORD {
        true => OWNER_WORD.to_owned(),
        false => word,
    })
}
