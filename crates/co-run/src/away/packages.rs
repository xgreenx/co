//! The packages that a build brings from outside: a machine without a network has those of `main` alone.

use std::collections::BTreeSet;

use co_core::Sha;
use serde::Deserialize;

use super::{
    Stays,
    git::Git,
};

/// A `Cargo.lock`.
#[derive(Deserialize)]
struct Lock {
    #[serde(default)]
    package: Vec<Package>,
}

/// One package of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub(crate) struct Package {
    pub(crate) name: String,
    pub(crate) version: String,
    /// Where it comes from; none for one of the repository's own.
    source: Option<String>,
}

impl Package {
    /// The files that lock what npm and pnpm bring, which cargo reads nothing of.
    pub(crate) const OF_NODE: [&str; 2] = ["package-lock.json", "pnpm-lock.yaml"];

    /// Those from outside that a `Cargo.lock` of `commit` names and none of `main` does.
    pub(crate) fn beyond(
        git: &Git<'_>,
        commit: &Sha,
        main: &Sha,
    ) -> Result<BTreeSet<Package>, Stays> {
        let locks = |commit: &Sha| -> Result<BTreeSet<String>, Stays> {
            let files = git.files(commit)?.into_iter();
            let locks =
                files.filter(|(file, _)| file.rsplit('/').next() == Some("Cargo.lock"));
            Ok(locks.map(|(_, id)| id).collect())
        };
        let (own, held) = (locks(commit)?, locks(main)?);
        if own.is_subset(&held) {
            return Ok(BTreeSet::new());
        }
        Ok(&Package::named(git, &own)? - &Package::named(git, &held)?)
    }

    /// Those from outside that `locks` name.
    fn named(
        git: &Git<'_>,
        locks: &BTreeSet<String>,
    ) -> Result<BTreeSet<Package>, Stays> {
        let mut named = BTreeSet::new();
        for text in git.held(locks.iter().map(String::as_str))? {
            let lock: Lock = toml::from_slice(&text).map_err(|error| {
                Stays::Here(format!("its Cargo.lock is not read: {error}"))
            })?;
            let outside = lock.package.into_iter().filter(|one| one.source.is_some());
            named.extend(outside);
        }
        Ok(named)
    }
}
