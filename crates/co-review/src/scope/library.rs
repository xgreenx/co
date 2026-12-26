//! Whether a file is the source of a library that others can use, as the manifests of its packages at the head tell.

use std::{
    collections::HashMap,
    iter,
};

use serde::{
    Deserialize,
    de::IgnoredAny,
};

/// The texts of files at the head of a change, by path; none for one that the head lacks.
pub type HeadFiles = HashMap<String, Option<String>>;

/// The manifest of a package.
const MANIFEST: &str = "Cargo.toml";
/// A package's library, where its manifest names none.
const LIBRARY: &str = "src/lib.rs";

/// A `Cargo.toml`, read as far as it tells a published library.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Manifest {
    package: Option<Package>,
    lib: Option<IgnoredAny>,
    workspace: Option<Workspace>,
}

/// A package's own settings, or those a workspace gives its packages.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Package {
    publish: Option<Publish>,
}

/// A workspace, by what it gives its packages.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Workspace {
    package: Option<Package>,
}

/// Where a package may be published.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Publish {
    /// Anywhere, or nowhere.
    Allowed(bool),
    /// To these registries alone; nowhere for none.
    Registries(Vec<IgnoredAny>),
    /// As the workspace says.
    Inherited {
        #[expect(
            dead_code,
            reason = "`publish.workspace = true` is the one form Cargo reads"
        )]
        workspace: bool,
    },
}

impl Publish {
    /// Whether `publish` lets a package out; `workspace` gives what an inherited one says.
    fn lets_out(
        publish: Option<&Publish>,
        workspace: impl FnOnce() -> Option<Publish>,
    ) -> bool {
        match publish {
            Some(Publish::Inherited { .. }) => Publish::allows(workspace().as_ref()),
            publish => Publish::allows(publish),
        }
    }

    /// Whether `publish`, as it stands, lets a package out: it says neither `false` nor `[]`.
    fn allows(publish: Option<&Publish>) -> bool {
        match publish {
            Some(Publish::Allowed(allowed)) => *allowed,
            Some(Publish::Registries(registries)) => !registries.is_empty(),
            None | Some(Publish::Inherited { .. }) => true,
        }
    }
}

/// The packages of a change, by the texts of `files` at its head.
pub(crate) struct Packages<'t> {
    files: &'t HeadFiles,
}

impl<'t> Packages<'t> {
    pub(crate) fn of(files: &'t HeadFiles) -> Packages<'t> {
        Packages { files }
    }

    /// The files that tell of the package of `path`: the manifest and the library of each folder above it.
    pub(crate) fn telling(path: &str) -> impl Iterator<Item = String> {
        Packages::above(path).flat_map(|folder| {
            [
                Packages::at(folder, MANIFEST),
                Packages::at(folder, LIBRARY),
            ]
        })
    }

    /// Whether `path` is the source of a library: the nearest manifest above it that has a `[package]` has a library,
    /// publishes it, and holds `path` in its `src` but for its programs.
    pub(crate) fn library(&self, path: &str) -> bool {
        let mut manifests = Packages::above(path)
            .filter_map(|folder| Some((folder, self.manifest(folder)?)));
        let Some((folder, manifest)) = manifests
            .by_ref()
            .find(|(_, manifest)| manifest.package.is_some())
        else {
            return false;
        };
        let inside = match folder {
            "" => path,
            folder => &path[folder.len() + 1..],
        };
        let program = inside == "src/main.rs" || inside.starts_with("src/bin/");
        let has_library =
            manifest.lib.is_some() || self.text(&Packages::at(folder, LIBRARY)).is_some();
        let publish = manifest
            .package
            .as_ref()
            .and_then(|package| package.publish.as_ref());
        // An inherited setting comes from the workspace's own manifest: this one, or the nearest above that has one.
        let workspace = || {
            let workspace = manifest
                .workspace
                .or_else(|| manifests.find_map(|(_, above)| above.workspace))?;
            workspace.package?.publish
        };
        inside.starts_with("src/")
            && !program
            && has_library
            && Publish::lets_out(publish, workspace)
    }

    /// The manifest in `folder`; none where there is none or it does not read.
    fn manifest(&self, folder: &str) -> Option<Manifest> {
        let text = self.text(&Packages::at(folder, MANIFEST))?;
        toml::from_str(text)
            .inspect_err(|error| tracing::debug!(folder, %error, "co-review: a manifest does not read"))
            .ok()
    }

    fn text(&self, path: &str) -> Option<&str> {
        self.files.get(path)?.as_deref()
    }

    /// Each folder above `path`, the nearest first, the repository's own last as "".
    fn above(path: &str) -> impl Iterator<Item = &str> {
        let folders = iter::successors(Some(path), |path| {
            path.rsplit_once('/').map(|(folder, _)| folder)
        });
        folders.skip(1).chain(iter::once(""))
    }

    /// `name` in `folder`.
    fn at(folder: &str, name: &str) -> String {
        match folder {
            "" => name.to_owned(),
            folder => format!("{folder}/{name}"),
        }
    }
}
