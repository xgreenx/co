//! What the company calls a role, as a word in a sentence.

use std::{
    fmt::{
        self,
        Display,
        Formatter,
    },
    sync::LazyLock,
};

use co_core::{
    Build,
    ConfigError,
    RoleNames,
};

/// The names in the `roles.toml` this program serves, read once.
static NAMES: LazyLock<Result<RoleNames, ConfigError>> =
    LazyLock::new(|| Build::compiled().role_names());

/// The names a running program prints: one that asks by them takes back what it said. The first call reads them.
pub fn names() -> Result<&'static RoleNames, &'static ConfigError> {
    NAMES.as_ref()
}

/// A role as people and members read it; what a program reads back keeps the key, and so does a sentence where
/// `roles.toml` does not read: the command that needs the file refuses it.
#[derive(Clone, Copy, Debug)]
pub struct Called<'k>(&'k str);

/// The role with `key`, by what the company calls it. `{:#}` writes a key as prose: `team lead`.
pub fn called(key: &str) -> Called<'_> {
    Called(key)
}

impl Display for Called<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Called(key) = *self;
        match names().map_or(key, |names| names.called(key)) {
            same if same == key && f.alternate() => f.write_str(&key.replace('-', " ")),
            name => f.pad(name),
        }
    }
}

/// A plan's row as people read it: the file keeps a role's key in `free (<role>)`, and this names it as the company does.
pub fn row(line: &str) -> String {
    let mut parts = line.split("free (");
    let mut read = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        read += "free (";
        match part.split_once(')') {
            Some((key, rest)) => read += &format!("{}){rest}", called(key)),
            None => read += part,
        }
    }
    read
}
