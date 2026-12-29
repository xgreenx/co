//! Which packages ask a network, a database or another program: ours of public ones, and the rows of a project. Crates and
//! packages of npm stand apart, since one name may be both.

use crate::facts::{
    crate_of,
    last,
};
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    de::Error as _,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::LazyLock,
};
use toml::de::Error as TomlError;

/// The packages that everybody may use.
#[expect(
    clippy::expect_used,
    reason = "each test of this lint reads the file, which no user can change"
)]
static PUBLIC: LazyLock<Known> = LazyLock::new(|| {
    toml::from_str(include_str!("packages.toml")).expect("the file of this folder reads")
});

/// The packages of the file beside this one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Known {
    /// The packages that open a socket themselves.
    sockets: Vec<String>,
    package: Vec<Package>,
    module: Vec<Module>,
}

/// What is known of a package, or of all whose names begin alike.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Package {
    /// Its name as a crate's, with `_` for each `-`; one that ends in `*` fits each that begins so.
    #[serde(deserialize_with = "crate_name")]
    name: String,
    /// The names of its calls that ask; none where it asks nobody.
    #[serde(default)]
    calls: Vec<String>,
    /// The parts of which a call's path holds one where it asks; none where the name alone tells.
    #[serde(default)]
    within: Vec<String>,
}

/// What is known of a package of npm, or of all whose names begin alike.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Module {
    /// Its name, without what follows it in an import; one that ends in `*` fits each that begins so.
    #[serde(deserialize_with = "module_name")]
    name: String,
    /// The names of its calls that ask, `default` for what it is called by itself; none where it asks nobody.
    #[serde(default)]
    calls: Vec<String>,
    /// Those of `calls` that answer with a client, whose calls ask as well.
    #[serde(default)]
    gives: Vec<String>,
}

impl Module {
    /// Those that everybody may use.
    pub(crate) fn public() -> &'static [Module] {
        &PUBLIC.module
    }
}

/// The name of a package's crate.
fn crate_name<'de, D: Deserializer<'de>>(found: D) -> Result<String, D::Error> {
    String::deserialize(found).map(|name| name.replace('-', "_"))
}

/// The name of a package of npm. No import would fit one with a folder of the package behind it.
fn module_name<'de, D: Deserializer<'de>>(found: D) -> Result<String, D::Error> {
    let name = String::deserialize(found)?;
    let parts = if name.starts_with('@') { 2 } else { 1 };
    match name.match_indices('/').nth(parts - 1) {
        Some((end, _)) => Err(D::Error::custom(format!(
            "`{name}` is a part of the package `{}`: a row goes by the package",
            &name[..end]
        ))),
        None => Ok(name),
    }
}

impl Package {
    /// How closely it fits `name`, a crate's: the more letters, the closer, and a whole name the closest; none where it is
    /// another's.
    fn fits(&self, name: &str) -> Option<usize> {
        match self.name.strip_suffix('*') {
            Some(begins) => name.starts_with(begins).then_some(begins.len()),
            None => (name == self.name).then_some(name.len() + 1),
        }
    }

    /// Whether the call of `path` asks.
    fn asks(&self, path: &str) -> bool {
        let name = last(path);
        self.calls.iter().any(|call| call == name)
            && (self.within.is_empty()
                || self.within.iter().any(|part| path.contains(part.as_str())))
    }
}

/// What a call asks, by its package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asking {
    /// Another machine or program.
    Asks,
    /// Nobody.
    Nobody,
    /// Nobody told: the package leads to a socket, and no row names it.
    NotKnown,
}

/// The packages of a project.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Packages<'p> {
    /// The rows of its own, which go before ours.
    pub(crate) own: &'p [Package],
    /// Its crates of other people that lead to a socket.
    pub(crate) leads: &'p BTreeSet<String>,
}

impl<'p> Packages<'p> {
    /// What the call of `path` asks.
    pub(crate) fn asking(&self, path: &str) -> Asking {
        let of = crate_of(path);
        let row = |rows: &'p [Package]| {
            let fits = rows.iter().filter_map(|row| Some((row.fits(of)?, row)));
            fits.max_by_key(|(closely, _)| *closely).map(|(_, row)| row)
        };
        match row(self.own).or_else(|| row(&PUBLIC.package)) {
            Some(row) if row.asks(path) => Asking::Asks,
            Some(_) => Asking::Nobody,
            None if self.leads.contains(of) => Asking::NotKnown,
            None => Asking::Nobody,
        }
    }
}

/// A `Cargo.lock`.
#[derive(Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Lock {
    #[serde(default)]
    package: Vec<Locked>,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Locked {
    name: String,
    version: String,
    /// Where it comes from; none of one in the repository.
    source: Option<String>,
    /// Each by its name, with its version behind a space where the lock has several.
    #[serde(default)]
    dependencies: Vec<String>,
}

impl Lock {
    pub(crate) fn read(text: &str) -> Result<Lock, TomlError> {
        toml::from_str(text)
    }

    /// The crates that lead to a socket, by the names that code calls them.
    pub(crate) fn leads(&self) -> BTreeSet<String> {
        let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for package in &self.package {
            for on in &package.dependencies {
                let on = on.split(' ').next().unwrap_or(on);
                users.entry(on).or_default().push(&package.name);
            }
        }
        let mut leads = BTreeSet::new();
        let mut next: Vec<&str> = PUBLIC.sockets.iter().map(String::as_str).collect();
        while let Some(one) = next.pop() {
            for user in users.get(one).into_iter().flatten() {
                if leads.insert(user.replace('-', "_")) {
                    next.push(user);
                }
            }
        }
        leads
    }
}
