//! `[row_end]` of `build/memory.toml`: whom the end of a row asks for what the next one would meet too, and by what.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::{
    Build,
    ConfigError,
};

/// The file that holds it.
pub const MEMORY: &str = "memory.toml";

/// What the end of a row asks its member by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsksBy {
    /// For a sentence.
    Sentence,
    /// By the lines of its summary on what was tried and failed.
    Drafts,
}

/// Some of the members, as the file says it: `"nobody"`, `"all"`, or a list of names.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
enum Members {
    Alike(Alike),
    Named(BTreeSet<String>),
}

/// Everybody alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Alike {
    Nobody,
    All,
}

/// `[row_end]` as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    #[serde(default)]
    asks: Members,
    #[serde(default)]
    drafts: Members,
}

/// `[row_end]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct RowEnd {
    asks: Members,
    drafts: Members,
}

/// A table by which a member would be asked in both ways.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("`asks` and `drafts` of `[row_end]` both name {0}: a member is asked in one way")]
pub struct RowEndError(String);

/// What of the file is read here. Whoever reads the whole file refuses a key that nobody knows.
#[derive(Deserialize)]
struct Held {
    #[serde(default)]
    row_end: RowEnd,
}

impl Default for Members {
    fn default() -> Members {
        Members::Alike(Alike::Nobody)
    }
}

impl Members {
    fn all(&self) -> bool {
        *self == Members::Alike(Alike::All)
    }

    fn names(&self, name: &str) -> bool {
        matches!(self, Members::Named(names) if names.contains(name))
    }

    fn holds_anybody(&self) -> bool {
        match self {
            Members::Alike(alike) => *alike == Alike::All,
            Members::Named(names) => !names.is_empty(),
        }
    }
}

impl TryFrom<Written> for RowEnd {
    type Error = RowEndError;

    fn try_from(Written { asks, drafts }: Written) -> Result<RowEnd, RowEndError> {
        let both = match (&asks, &drafts) {
            (Members::Named(asks), Members::Named(drafts)) => {
                asks.intersection(drafts).next().cloned()
            }
            _ => (asks.all() && drafts.all()).then(|| "all".to_owned()),
        };
        match both {
            Some(name) => Err(RowEndError(name)),
            None => Ok(RowEnd { asks, drafts }),
        }
    }
}

impl RowEnd {
    /// That of `build`, read at each end of a row.
    pub fn of(build: &Build) -> Result<RowEnd, ConfigError> {
        let held = build.read_if_there::<Held>(MEMORY)?;
        Ok(held.map(|held| held.row_end).unwrap_or_default())
    }

    /// How the member with this name is asked; none where nobody counts its answer. Its name counts before `all`.
    pub fn way(&self, name: &str) -> Option<AsksBy> {
        if self.drafts.names(name) {
            Some(AsksBy::Drafts)
        } else if self.asks.names(name) || self.asks.all() {
            Some(AsksBy::Sentence)
        } else {
            self.drafts.all().then_some(AsksBy::Drafts)
        }
    }

    /// Each name that `asks` or `drafts` lists, with that key.
    pub fn named(&self) -> impl Iterator<Item = (&'static str, &str)> {
        let keys = [("asks", &self.asks), ("drafts", &self.drafts)];
        keys.into_iter().flat_map(|(key, members)| {
            let names = match members {
                Members::Named(names) => Some(names),
                Members::Alike(_) => None,
            };
            let names = names.into_iter().flatten();
            names.map(move |name| (key, name.as_str()))
        })
    }

    /// Whether anybody is asked for a sentence.
    pub fn asks_anybody(&self) -> bool {
        self.asks.holds_anybody()
    }

    /// Whether anybody is asked by drafts.
    pub fn drafts_for_anybody(&self) -> bool {
        self.drafts.holds_anybody()
    }
}
