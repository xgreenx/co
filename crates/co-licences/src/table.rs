//! `licences/crates.toml`: the licences a crate may name, and where the text of a crate without one comes from.

use std::collections::BTreeSet;

use indexmap::IndexMap;
use serde::Deserialize;

/// The table, as its file holds it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Table {
    pub(crate) accepted: BTreeSet<String>,
    same_as: IndexMap<String, String>,
    from_repository: IndexMap<String, String>,
    mit: Mit,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mit {
    crates: BTreeSet<String>,
}

/// Where the text of a crate comes from whose package holds none.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Elsewhere {
    /// The file beside the table.
    File(String),
    /// The standard text, with the crate's authors.
    Mit,
    /// The package of the crate of this name.
    Crate(String),
}

impl Table {
    /// Takes the line of the crate `key` out of the table.
    pub(crate) fn take(&mut self, key: &str) -> Option<Elsewhere> {
        let same_as = self.same_as.shift_remove(key).map(Elsewhere::Crate);
        let mit = self.mit.crates.remove(key).then_some(Elsewhere::Mit);
        let file = self.from_repository.shift_remove(key).map(Elsewhere::File);
        file.or(mit).or(same_as)
    }

    /// The crates whose line nobody took.
    pub(crate) fn left(self) -> impl Iterator<Item = String> {
        let named = self
            .same_as
            .into_keys()
            .chain(self.from_repository.into_keys());
        named.chain(self.mit.crates)
    }
}
