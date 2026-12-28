//! What each package of a workspace is built with, by its `Cargo.lock` and its manifests.

use serde::Deserialize;
use std::collections::{
    BTreeMap,
    BTreeSet,
};
use toml::de::Error;

/// The feature that a dependency has where no manifest turns it off.
const DEFAULT: &str = "default";

/// The packages of a workspace and those of others.
pub(crate) struct Dependencies {
    lock: Lock,
    /// The features that the manifests ask for, by the package that has them: cargo builds it once, with all of them.
    features: BTreeMap<String, BTreeSet<String>>,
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

/// A `Cargo.toml`.
#[derive(Deserialize)]
struct Manifest {
    #[serde(flatten)]
    always: Asked,
    /// What it asks for on some systems alone.
    #[serde(default)]
    target: BTreeMap<String, Asked>,
}

/// The dependencies that a manifest asks for.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Asked {
    #[serde(default)]
    dependencies: BTreeMap<String, Dependency>,
    #[serde(default)]
    dev_dependencies: BTreeMap<String, Dependency>,
    #[serde(default)]
    build_dependencies: BTreeMap<String, Dependency>,
}

/// One of them.
#[derive(Deserialize)]
#[serde(untagged)]
enum Dependency {
    /// Its version alone, which the lock file tells better.
    Version(#[expect(dead_code, reason = "its form is what it is known by")] String),
    /// More about it.
    With(With),
}

/// What a manifest says of a dependency.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct With {
    /// Its own name, where the manifest gives it another.
    package: Option<String>,
    #[serde(default)]
    features: BTreeSet<String>,
    default_features: Option<bool>,
}

impl Dependencies {
    /// Those by the text `lock` of a `Cargo.lock` and the texts of the `manifests`.
    pub(crate) fn read<'t>(
        lock: &str,
        manifests: impl Iterator<Item = &'t String>,
    ) -> Result<Dependencies, Error> {
        let mut features: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for manifest in manifests {
            let Manifest { always, target } = toml::from_str(manifest)?;
            for asked in target.into_values().chain([always]) {
                let all = asked.dependencies.into_iter();
                let all = all.chain(asked.dev_dependencies);
                for (name, dependency) in all.chain(asked.build_dependencies) {
                    let (name, asked) = dependency.features(name);
                    features.entry(name).or_default().extend(asked);
                }
            }
        }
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
            let mut parts = self.asked_of(own);
            while let Some(package) = open.pop() {
                for dependency in &package.dependencies {
                    // `<name>`, `<name> <version>` or `<name> <version> (<source>)`.
                    let mut words = dependency.split(' ');
                    let name = words.next().unwrap_or_default();
                    let version = words.next();
                    let those = named.get(name).into_iter().flatten().copied();
                    // One of the repository's has a list of its own, and the code tells who uses it.
                    let those = those.filter(|one| {
                        one.source.is_some()
                            && version.is_none_or(|version| one.version == version)
                    });
                    for one in those {
                        if met.insert((&one.name, &one.version, &one.source)) {
                            open.push(one);
                        }
                    }
                }
                if package.source.is_some() {
                    parts.extend(self.asked_of(package));
                    parts.extend([package.name.clone(), package.version.clone()]);
                    parts.extend(package.source.iter().chain(&package.checksum).cloned());
                    parts.extend(package.dependencies.iter().cloned());
                }
            }
            (own.name.as_str(), parts)
        })
    }

    /// The features of `package`.
    fn asked_of(&self, package: &Locked) -> Vec<String> {
        let asked = self.features.get(&package.name).into_iter().flatten();
        asked.cloned().collect()
    }
}

impl Dependency {
    /// Its own name, where the manifest calls it `name`, and its features there.
    fn features(self, name: String) -> (String, BTreeSet<String>) {
        match self {
            Dependency::Version(_) => (name, [DEFAULT.to_owned()].into()),
            Dependency::With(With {
                package,
                mut features,
                default_features,
            }) => {
                if default_features != Some(false) {
                    features.insert(DEFAULT.to_owned());
                }
                (package.unwrap_or(name), features)
            }
        }
    }
}
