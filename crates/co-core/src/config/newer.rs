//! Keys that a settings file has ready for a later version of co: an older one leaves them out and tells of each.

use std::{
    fmt::{
        self,
        Display,
        Formatter,
    },
    sync::OnceLock,
};

use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};
use toml::{
    Table,
    Value,
    de::Error as TomlError,
};

use super::ConfigError;

/// The table that says from which version on a key is known: its path, and the time of the commit that brings it.
const NEWER: &str = "newer";

/// This program's version, which it names at its start.
static HERE: OnceLock<SettingsReader> = OnceLock::new();

/// What an older version may leave out of a file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaves {
    /// Any key.
    Any,
    /// A key at the top that is `true` or `false`: no entry loses a condition with it, and an older version does what it
    /// did before the key was there.
    Switches,
    /// Nothing: a missing key could open what the file closes.
    Nothing,
}

impl Leaves {
    /// What the file `name` allows. One that isn't named here allows nothing.
    fn of(name: &str) -> Leaves {
        match name {
            "alerts.toml" | "asks.toml" | "budget.toml" | "deploys.toml"
            | "fresh.toml" | "issues.toml" | "lints.toml" | "outside.toml"
            | "prices.toml" | "questions.toml" | "reader.toml" | "recall.toml"
            | "reviews.toml" | "scopes.toml" | "shape.toml" | "tests.toml"
            | "times.toml" | "triggers.toml" => Leaves::Any,
            super::ROUTING | "shell.toml" => Leaves::Switches,
            _ => Leaves::Nothing,
        }
    }
}

/// Why a file's table of newer keys is refused.
#[derive(Debug, thiserror::Error)]
pub enum NewerError {
    /// A file in which a missing key could open something.
    #[error(
        "no key of this file waits for a later version, for without it something could stand open"
    )]
    Closed,
    /// A key inside a file of which only switches may wait.
    #[error(
        "{0:?} is no switch at the top of the file, and nothing else of this file waits for a later version"
    )]
    NoSwitch(String),
    /// A path that leads to no key.
    #[error("{0:?} names no key of this file")]
    NoKey(String),
    /// A time without its offset or its hour.
    #[error("{0:?} has {1}, which is no time of a commit, such as 2026-01-31T12:00:00Z")]
    NoTime(String, String),
    /// A time at which no version can have been made.
    #[error("{0:?} waits for a version of {1}, which is still to come")]
    ToCome(String, Timestamp),
    /// A key that this version knows, which would be read as if it were not there.
    #[error("{0:?} is known to this version, so the time of its line is wrong")]
    Known(String),
}

/// A key and the version it waits for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WaitingKey {
    /// Its path from the top of the file.
    pub key: String,
    /// The time of the commit that brings it.
    pub since: Timestamp,
}

impl Display for WaitingKey {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "`{}`, of the version of {}", self.key, self.since)
    }
}

/// The keys that a file has ready for a later version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    /// Those this version is too old for, so it left them out.
    pub passed: Vec<WaitingKey>,
    /// Those it is new enough for: their lines have done their work.
    pub over: Vec<WaitingKey>,
}

/// The version that reads the settings.
#[derive(Clone, Copy, Debug)]
pub struct SettingsReader {
    /// The time of the commit it was built from; none for a development build, which counts as the newest.
    pub built_from: Option<Timestamp>,
}

impl SettingsReader {
    /// This program: the newest, unless [`SettingsReader::serve`] named it.
    pub fn here() -> SettingsReader {
        HERE.get()
            .copied()
            .unwrap_or(SettingsReader { built_from: None })
    }

    /// Names this as the version of the program that runs; one named before stays.
    pub fn serve(self) {
        HERE.get_or_init(|| self);
    }

    /// `text`, the build file `name`, as a `T`, and its keys for a later version.
    pub fn read<T: DeserializeOwned>(
        self,
        name: &str,
        text: &str,
    ) -> Result<(T, Waiting), ConfigError> {
        let toml = |source: TomlError| ConfigError::Toml {
            name: name.to_owned(),
            source: Box::new(source),
        };
        // Read from the text wherever it can be: an error then names its line.
        let as_it_is = || {
            toml::from_str(text)
                .map(|read| (read, Waiting::default()))
                .map_err(toml)
        };
        if !text.contains(NEWER) {
            return as_it_is();
        }
        let mut file: Table = toml::from_str(text).map_err(toml)?;
        // A `newer` that is no table is a key like any other.
        let Some(Value::Table(newer)) = file.remove(NEWER) else {
            return as_it_is();
        };
        let refused = |source| ConfigError::Newer {
            name: name.to_owned(),
            source,
        };
        let whole = file.clone();
        let waiting = self.pass(name, &mut file, newer).map_err(refused)?;
        for WaitingKey { key, .. } in &waiting.passed {
            let reads = |change: fn(&mut Table, &str) -> bool| {
                let mut with = whole.clone();
                for other in waiting.passed.iter().filter(|other| other.key != *key) {
                    at(&mut with, &other.key, take);
                }
                at(&mut with, key, change);
                with.try_into::<T>().is_ok()
            };
            // A type that reads past any key says nothing of this one.
            if reads(|_, _| true) && !reads(unname) {
                return Err(refused(NewerError::Known(key.clone())));
            }
        }
        Ok((file.try_into().map_err(toml)?, waiting))
    }

    /// Takes the keys out of `file` that this version is too old for.
    fn pass(
        self,
        name: &str,
        file: &mut Table,
        newer: Table,
    ) -> Result<Waiting, NewerError> {
        let leaves = Leaves::of(name);
        if leaves == Leaves::Nothing {
            return Err(NewerError::Closed);
        }
        let mut waiting = Waiting::default();
        for (key, time) in newer {
            if leaves == Leaves::Switches && !file.get(&key).is_some_and(Value::is_bool) {
                return Err(NewerError::NoSwitch(key));
            }
            let since = time
                .as_datetime()
                .and_then(|time| time.to_string().parse().ok());
            let Some(since) = since else {
                return Err(NewerError::NoTime(key, time.to_string()));
            };
            if since > Timestamp::now() {
                return Err(NewerError::ToCome(key, since));
            }
            let mut without = file.clone();
            if !at(&mut without, &key, take) {
                return Err(NewerError::NoKey(key));
            }
            let old = self.built_from.is_some_and(|built| built < since);
            let keys = match old {
                true => &mut waiting.passed,
                false => &mut waiting.over,
            };
            keys.push(WaitingKey { key, since });
            if old {
                *file = without;
            }
        }
        Ok(waiting)
    }
}

/// Has `change` change each table of `table` that `path` leads to, in a list each entry's, by the path's last name;
/// whether one did.
fn at(table: &mut Table, path: &str, change: fn(&mut Table, &str) -> bool) -> bool {
    let Some((first, rest)) = path.split_once('.') else {
        return change(table, path);
    };
    match table.get_mut(first) {
        Some(Value::Table(inner)) => at(inner, rest, change),
        Some(Value::Array(entries)) => entries
            .iter_mut()
            .filter_map(Value::as_table_mut)
            .map(|entry| at(entry, rest, change))
            // Each entry, not only up to the first that has it.
            .filter(|found| *found)
            .count()
            .gt(&0),
        _ => false,
    }
}

/// Takes the key `name` out of `table`.
fn take(table: &mut Table, name: &str) -> bool {
    table.remove(name).is_some()
}

/// Gives the key `name` of `table` a name that no version knows.
fn unname(table: &mut Table, name: &str) -> bool {
    let value = table.remove(name);
    value.is_some_and(|value| table.insert(format!("{name}?"), value).is_none())
}
