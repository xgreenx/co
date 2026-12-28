//! What each package of a workspace is built with, by its `Cargo.lock` and what cargo says of the build.

use serde::Deserialize;
use std::collections::{
    BTreeMap,
    BTreeSet,
};
use toml::de::Error;

/// The features that each package was built with, by its name and version: cargo builds one with all that any other asks for,
/// more than once where it runs as a macro or a build script too.
pub(crate) type Features = BTreeMap<(String, String), BTreeSet<String>>;

/// The packages of a workspace and those of others.
pub(crate) struct Dependencies<'f> {
    lock: Lock,
    features: &'f Features,
}

/// A `Cargo.lock`.
#[derive(Deserialize)]
struct Lock {
    #[serde(default)]
    package: Vec<Locked>,
}

/// A package there.
#[derive(Deserialize)]
struct Locked {
    name: String,
    version: String,
    /// Where it comes from; none for one of the repository.
    source: Option<String>,
    checksum: Option<String>,
    /// Each by its name, with the version where there are several.
    #[serde(default)]
    dependencies: Vec<String>,
}

impl Locked {
    /// Those of `named`, each package by its name, that it is built with.
    fn uses<'l>(
        &self,
        named: &BTreeMap<&str, Vec<&'l Locked>>,
    ) -> impl Iterator<Item = &'l Locked> {
        self.dependencies.iter().flat_map(|dependency| {
            // `<name>`, `<name> <version>` or `<name> <version> (<source>)`.
            let mut words = dependency.split(' ');
            let name = words.next().unwrap_or_default();
            let version = words.next();
            let those = named.get(name).into_iter().flatten().copied();
            those.filter(move |one| version.is_none_or(|version| one.version == version))
        })
    }
}

impl<'f> Dependencies<'f> {
    /// Those by the text `lock` of a `Cargo.lock`, built with `features`.
    pub(crate) fn read(
        lock: &str,
        features: &'f Features,
    ) -> Result<Dependencies<'f>, Error> {
        Ok(Dependencies {
            lock: toml::from_str(lock)?,
            features,
        })
    }

    /// The packages of the repository, each with all that decides how it and what it is built with come out of cargo.
    pub(crate) fn of_ours(&self) -> impl Iterator<Item = (&str, Vec<String>)> {
        let mut named: BTreeMap<&str, Vec<&Locked>> = BTreeMap::new();
        for package in &self.lock.package {
            named.entry(&package.name).or_default().push(package);
        }
        let ours = self.lock.package.iter().filter(|one| one.source.is_none());
        ours.map(move |own| {
            let mut met = BTreeSet::new();
            let mut open = vec![own];
            let mut parts = self.features_of(own);
            while let Some(package) = open.pop() {
                let outside = package.uses(&named).filter(|one| one.source.is_some());
                // One of the repository's has a list of its own, and the code tells who uses it.
                open.extend(
                    outside
                        .filter(|one| met.insert((&one.name, &one.version, &one.source))),
                );
                if package.source.is_some() {
                    parts.extend(self.features_of(package));
                    parts.extend([package.name.clone(), package.version.clone()]);
                    parts.extend(package.source.iter().chain(&package.checksum).cloned());
                    parts.extend(package.dependencies.iter().cloned());
                }
            }
            (own.name.as_str(), parts)
        })
    }

    /// The features of `package`.
    fn features_of(&self, package: &Locked) -> Vec<String> {
        let built = (package.name.clone(), package.version.clone());
        let features = self.features.get(&built).into_iter().flatten();
        features.cloned().collect()
    }
}
