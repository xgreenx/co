//! `second-look.toml`: who reads a request again after a push.

use std::{
    collections::BTreeSet,
    slice,
};

use co_core::{
    Build,
    ConfigError,
    Globs,
};
use serde::Deserialize;

use super::Step;

/// Files and the positions that read a change of them.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadBy {
    /// The files.
    pub files: Globs,
    /// The positions, by the keys of their roles.
    pub roles: Vec<String>,
}

impl ReadBy {
    fn names(&self, role: &str) -> bool {
        self.roles.iter().any(|named| named == role)
    }
}

/// Who reads a request again after a push that changes it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SecondLook {
    /// Whether every reviewer does, whatever the files that their approves name.
    pub enforce_reviews: bool,
    /// The files whose change every reviewer reads all the same.
    pub all_read: Globs,
    /// The files that nobody but these positions reads again, unless an approve names one: also a new one, and one of
    /// `all_read`. Of several entries that hold a file each counts.
    pub only_read_by: Vec<ReadBy>,
    /// The files whose change these positions read all the same, whatever `only_read_by` says.
    pub always_read_by: Vec<ReadBy>,
}

/// Every reviewer reads it again.
impl Default for SecondLook {
    fn default() -> SecondLook {
        SecondLook {
            enforce_reviews: true,
            all_read: Globs::default(),
            only_read_by: Vec::new(),
            always_read_by: Vec::new(),
        }
    }
}

impl SecondLook {
    /// The file's name.
    pub const FILE: &str = "second-look.toml";

    /// What `build` says; its default without the file. Refused where it names a position whose verdict nobody gives.
    pub fn of(build: &Build) -> Result<SecondLook, ConfigError> {
        let look: SecondLook = build.read_if_there(SecondLook::FILE)?.unwrap_or_default();
        let entries = look.only_read_by.iter().chain(&look.always_read_by);
        let mut named = entries.flat_map(|entry| &entry.roles).peekable();
        if named.peek().is_none() {
            return Ok(look);
        }
        let roles = build.roles()?;
        match named.find(|role| !roles.gives(slice::from_ref(*role))) {
            Some(role) => Err(ConfigError::Unseated {
                place: SecondLook::FILE.to_owned(),
                group: vec![role.clone()],
            }),
            None => Ok(look),
        }
    }

    /// `step` as the position `role` reads it: with the files that only others read apart.
    pub(crate) fn read_by(&self, role: &str, step: Step) -> Step {
        let always = |file: &str| {
            let mut entries = self.always_read_by.iter();
            entries.any(|entry| entry.names(role) && entry.files.holds(file))
        };
        let others = |file: &String| {
            let holding = || {
                let entries = self.only_read_by.iter();
                entries.filter(|entry| entry.files.holds(file))
            };
            holding().next().is_some()
                && !holding().any(|entry| entry.names(role))
                && !always(file)
        };
        type Files = BTreeSet<String>;
        let (mut apart, changed): (Files, Files) =
            step.changed.into_iter().partition(others);
        let (new_apart, new): (Files, Files) = step.new.into_iter().partition(others);
        apart.extend(new_apart);
        let step = Step {
            changed,
            new,
            all_read: None,
            others: apart,
        };
        let all_read = step
            .files()
            .find(|file| always(file) || self.all_read.holds(file))
            .map(str::to_owned);
        Step { all_read, ..step }
    }
}
