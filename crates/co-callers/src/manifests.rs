//! What a change of the manifests does to what cargo builds, by their texts and that of `Cargo.lock`: no cargo is started.

use crate::{
    links::Links,
    texts::{
        Ids,
        Texts,
    },
};
use std::collections::{
    BTreeMap,
    BTreeSet,
};
use toml::Value;

/// The versions of all packages.
pub(crate) const LOCK: &str = "Cargo.lock";
/// What cargo reads of a package or a workspace.
pub(crate) const MANIFEST: &str = "Cargo.toml";
/// What a dependency is built with: cargo builds it once, with all that any package asks for.
const FEATURES: [&str; 2] = ["features", "default-features"];
/// The table of what a workspace gives its packages, and the word by which one takes it.
const WORKSPACE: &str = "workspace";
/// The table of what is built for one system.
const TARGET: &str = "target";
const NORMAL: &str = "dependencies";
const DEV: &str = "dev-dependencies";
const BUILD: &str = "build-dependencies";
/// The tables of dependencies, each with its kind: cargo takes two of them by an older name too.
const TABLES: [(&str, &str); 5] = [
    (NORMAL, NORMAL),
    (DEV, DEV),
    ("dev_dependencies", DEV),
    (BUILD, BUILD),
    ("build_dependencies", BUILD),
];

/// A file of cargo's.
pub(crate) trait Cargos {
    /// The packages of others in a `Cargo.lock`.
    fn others_packages(&self) -> Vec<Value>;

    /// What a manifest asks of the features of its dependencies, each by its path.
    fn features(&self) -> BTreeMap<String, Value>;

    /// Whether a manifest is that of macros for the compiler.
    fn is_macro(&self) -> bool;

    /// Whether a manifest has an example whose tests run with the others.
    fn tests_examples(&self) -> bool;

    /// The name of a manifest's package.
    fn name(&self) -> Option<&str>;

    /// Every dependency of a manifest, those for one system too: its kind, its name and what stands there.
    fn dependencies(&self) -> Vec<(&'static str, &str, &Value)>;

    /// The dependencies of a manifest that its table `kind` takes from the workspace as they stand there, for every system.
    fn plain(&self, kind: &str) -> BTreeSet<&str>;

    /// Takes `name` out of the table `of`, and with the last one the table.
    fn forget(&mut self, of: &str, name: &str);
}

impl Cargos for Value {
    fn others_packages(&self) -> Vec<Value> {
        let all = self.get("package").and_then(Value::as_array);
        let all = all.into_iter().flatten();
        all.filter(|one| one.get("source").is_some())
            .cloned()
            .collect()
    }

    fn features(&self) -> BTreeMap<String, Value> {
        let mut found = BTreeMap::new();
        let mut open = vec![(String::new(), self)];
        while let Some((path, value)) = open.pop() {
            for (name, value) in value.as_table().into_iter().flatten() {
                let path = format!("{path}/{name}");
                if FEATURES.contains(&name.as_str()) {
                    found.insert(path, value.clone());
                } else {
                    open.push((path, value));
                }
            }
        }
        found
    }

    fn is_macro(&self) -> bool {
        let of_library = |key: &str| self.get("lib")?.get(key);
        let says = ["proc-macro", "proc_macro"]
            .iter()
            .any(|key| of_library(key).and_then(Value::as_bool) == Some(true));
        let kinds = ["crate-type", "crate_type"].iter().filter_map(|key| {
            let kinds = of_library(key)?.as_array()?;
            Some(kinds.iter().any(|kind| kind.as_str() == Some("proc-macro")))
        });
        says || kinds.into_iter().any(|is| is)
    }

    fn tests_examples(&self) -> bool {
        let all = self.get("example").and_then(Value::as_array);
        let test = |one: &Value| one.get("test").and_then(Value::as_bool);
        all.into_iter().flatten().any(|one| test(one) == Some(true))
    }

    fn name(&self) -> Option<&str> {
        self.get("package")?.get("name")?.as_str()
    }

    fn dependencies(&self) -> Vec<(&'static str, &str, &Value)> {
        let systems = self.get(TARGET).and_then(Value::as_table);
        let systems = systems.into_iter().flat_map(|all| all.values());
        let mut found = Vec::new();
        for table in systems.chain([self]) {
            for (written, kind) in TABLES {
                let own = table.get(written).and_then(Value::as_table);
                let own = own.into_iter().flatten();
                found.extend(own.map(|(name, says)| (kind, name.as_str(), says)));
            }
        }
        found
    }

    fn plain(&self, kind: &str) -> BTreeSet<&str> {
        let own = self.get(kind).and_then(Value::as_table);
        let taken =
            Value::Table([(WORKSPACE.to_owned(), true.into())].into_iter().collect());
        own.into_iter()
            .flatten()
            .filter(|(_, says)| **says == taken)
            .map(|(name, _)| name.as_str())
            .collect()
    }

    fn forget(&mut self, of: &str, name: &str) {
        let Some(all) = self.as_table_mut() else {
            return;
        };
        if let Some(own) = all.get_mut(of).and_then(Value::as_table_mut) {
            own.remove(name);
            if own.is_empty() {
                all.remove(of);
            }
        }
    }
}

/// The manifests of a repository's packages and its `Cargo.lock`, on one side of a change.
struct Side {
    /// The one at the top and that of each package, by their files.
    manifests: BTreeMap<String, Value>,
    lock: Option<Value>,
}

impl Side {
    /// Those of `files`, by their `texts`; none where one does not read.
    fn of(files: &BTreeSet<String>, texts: &Texts) -> Option<Side> {
        let read = |file: &str| {
            let text = texts.get(file)?;
            Some(text.parse().ok().map(Value::Table))
        };
        let manifests = files
            .iter()
            .filter_map(|file| Some(read(file)?.map(|one| (file.clone(), one))));
        Some(Side {
            manifests: manifests.collect::<Option<_>>()?,
            lock: read(LOCK).flatten(),
        })
    }

    /// What the workspace says of the dependency `name`.
    fn of_workspace(&self, name: &str) -> Option<&Value> {
        let top = self.manifests.get(MANIFEST)?;
        top.get(WORKSPACE)?.get(NORMAL)?.get(name)
    }

    /// The package that the dependency `name` means, of which its manifest says `says`.
    fn package_of<'s>(&'s self, name: &'s str, says: &'s Value) -> &'s str {
        let real = |says: &'s Value| says.get("package")?.as_str();
        real(says)
            .or_else(|| self.of_workspace(name).and_then(real))
            .unwrap_or(name)
    }

    /// The files of all packages that are built for the machine that compiles: macros, what a build script uses, and what
    /// these use.
    fn for_the_host(&self) -> BTreeSet<&str> {
        let used = |manifest: &'_ Value, of: &str| -> Vec<String> {
            let own = manifest.dependencies().into_iter();
            own.filter(|(kind, ..)| *kind == of)
                .map(|(_, name, says)| self.package_of(name, says).to_owned())
                .collect()
        };
        let mut open: Vec<String> = Vec::new();
        for manifest in self.manifests.values() {
            open.extend(used(manifest, BUILD));
            open.extend(
                manifest
                    .name()
                    .filter(|_| manifest.is_macro())
                    .map(str::to_owned),
            );
        }
        let mut found = BTreeSet::new();
        while let Some(package) = open.pop() {
            let own = self.manifests.iter();
            for (file, manifest) in own.filter(|(_, one)| one.name() == Some(&package)) {
                if found.insert(file.as_str()) {
                    open.extend(used(manifest, NORMAL));
                }
            }
        }
        found
    }

    /// Whether the workspace's dependency `name` is one package of others, which comes from no git and in one version.
    fn is_of_others(&self, name: &str) -> bool {
        let Some(says) = self.of_workspace(name) else {
            return false;
        };
        let real = self.package_of(name, says);
        let packages = self.lock.as_ref().and_then(|lock| lock.get("package"));
        let packages = packages.and_then(Value::as_array).into_iter().flatten();
        let mut own =
            packages.filter(|one| one.get("name").and_then(Value::as_str) == Some(real));
        let source = own.next().and_then(|one| one.get("source")?.as_str());
        source.is_some_and(|source| !source.starts_with("git+")) && own.next().is_none()
    }

    /// The packages beside that of `file` that ask for `name` always, with no feature of their own, and as `kind` or for more
    /// than that, but for those of `host`; by their files.
    fn asked_beside(
        &self,
        file: &str,
        host: &BTreeSet<&str>,
        kind: &str,
        name: &str,
    ) -> BTreeSet<&str> {
        let own = self.manifests.iter().filter(|(one, manifest)| {
            let asks = |kind: &str| manifest.plain(kind).contains(name);
            *one != file && !host.contains(one.as_str()) && (asks(NORMAL) || asks(kind))
        });
        own.map(|(file, _)| file.as_str()).collect()
    }
}

/// The manifests of a repository's packages, on both sides of a change.
pub(crate) struct Manifests([Side; 2]);

impl Manifests {
    /// The files that tell them: the manifest at the top, that of each package of `links`, and `Cargo.lock`.
    pub(crate) fn files(links: &Links) -> BTreeSet<String> {
        let own = links.packages.keys();
        let own = own.filter_map(|folder| Ids::led(folder, MANIFEST));
        own.chain([MANIFEST, LOCK].map(str::to_owned)).collect()
    }

    /// Those of `links` by the texts of each side; none where one does not read.
    pub(crate) fn of(links: &Links, was: &Texts, now: &Texts) -> Option<Manifests> {
        let mut files = Manifests::files(links);
        files.remove(LOCK);
        Some(Manifests([Side::of(&files, was)?, Side::of(&files, now)?]))
    }

    /// The files of the packages of `links` that are built for the machine that compiles, by their `texts`: their code runs as
    /// others are compiled.
    pub(crate) fn for_the_host(links: &Links, texts: &Texts) -> BTreeSet<String> {
        let side = Side::of(&Manifests::files(links), texts);
        let host = side.as_ref().map(Side::for_the_host).unwrap_or_default();
        host.into_iter().map(str::to_owned).collect()
    }

    /// Whether cargo builds the same by the manifest `file` on both sides, where it uses the same packages of others.
    pub(crate) fn build_alike(&self, file: &str) -> bool {
        let [was, now] = &self.0;
        let [Some(old), Some(new)] = [was, now].map(|side| side.manifests.get(file))
        else {
            return false;
        };
        let mut both = [old.clone(), new.clone()];
        for manifest in &mut both {
            manifest.forget("package", "metadata");
        }
        for kind in [NORMAL, DEV] {
            let [old, new] = [old, new].map(|manifest| manifest.plain(kind));
            let differing = old.symmetric_difference(&new);
            let anyway: Vec<&&str> = differing
                .filter(|name| self.asked_anyway(file, kind, name))
                .collect();
            for manifest in &mut both {
                anyway.iter().for_each(|name| manifest.forget(kind, name));
            }
        }
        for manifest in &mut both {
            self.forget_unused(manifest);
        }
        let [old, new] = both;
        old == new
    }

    /// Whether cargo builds the package `name` the same with the package of `file` asking for it as a `kind` and without.
    fn asked_anyway(&self, file: &str, kind: &str, name: &str) -> bool {
        let [was, now] = self.0.each_ref().map(|side| {
            let host = side.for_the_host();
            let may = !host.contains(file) && side.is_of_others(name);
            may.then(|| side.asked_beside(file, &host, kind, name))
        });
        was.zip(now)
            .is_some_and(|(was, now)| !was.is_disjoint(&now))
    }

    /// Takes out what a workspace's `manifest` says of dependencies that no package names on either side.
    fn forget_unused(&self, manifest: &mut Value) {
        let all = self.0.iter().flat_map(|side| side.manifests.values());
        let used: BTreeSet<&str> = all
            .flat_map(Cargos::dependencies)
            .map(|(_, name, _)| name)
            .collect();
        let Some(workspace) = manifest.get_mut(WORKSPACE) else {
            return;
        };
        let given = workspace.get(NORMAL).and_then(Value::as_table);
        let names = given.into_iter().flat_map(|given| given.keys());
        let unused: Vec<String> = names
            .filter(|name| !used.contains(name.as_str()))
            .cloned()
            .collect();
        for name in unused {
            workspace.forget(NORMAL, &name);
        }
    }
}
