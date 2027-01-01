//! What a package's manifest says of the size of its build.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
};

use serde::{
    Deserialize,
    de::IgnoredAny,
};

/// A `Cargo.toml`, read as far as the queue needs it.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Manifest {
    package: Option<IgnoredAny>,
    workspace: Option<Workspace>,
    patch: Option<IgnoredAny>,
    target: BTreeMap<String, Needs>,
    #[serde(flatten)]
    needs: Needs,
}

/// A workspace's own members and dependencies.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Workspace {
    members: Vec<String>,
    exclude: Vec<String>,
    dependencies: BTreeMap<String, Need>,
}

/// The dependencies of a package, on every platform or on one.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Needs {
    dependencies: BTreeMap<String, Need>,
    dev_dependencies: BTreeMap<String, Need>,
    build_dependencies: BTreeMap<String, Need>,
}

/// Where one dependency comes from.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Need {
    Version(
        #[expect(
            dead_code,
            reason = "a version alone says that it comes from the registry"
        )]
        String,
    ),
    Detailed {
        path: Option<IgnoredAny>,
        git: Option<IgnoredAny>,
    },
}

impl Manifest {
    /// The one in `folder`; none where there is none that reads.
    pub(crate) fn of(folder: &Path) -> Option<Manifest> {
        Manifest::read(&fs::read_to_string(folder.join("Cargo.toml")).ok()?)
    }

    /// The one that `text` is; none where it does not read.
    pub(crate) fn read(text: &str) -> Option<Manifest> {
        toml::from_str(text).ok()
    }

    /// Whether it is the root of the workspace that the package in `folder`, a path from here, belongs to.
    pub(crate) fn holds(&self, folder: &Path) -> bool {
        self.workspace.as_ref().is_some_and(|workspace| {
            let mut excluded = workspace.exclude.iter();
            !excluded.any(|own| folder.starts_with(own.trim_start_matches("./")))
        })
    }

    /// Whether it is the root of a workspace.
    pub(crate) fn is_workspace(&self) -> bool {
        self.workspace.is_some()
    }

    /// Whether it is one package that takes no code but its own and the registry's.
    pub(crate) fn alone(&self) -> bool {
        let workspace = self.workspace.iter();
        let members = workspace
            .clone()
            .any(|workspace| !workspace.members.is_empty());
        let shared = workspace.flat_map(|workspace| workspace.dependencies.values());
        let needs = self
            .target
            .values()
            .chain([&self.needs])
            .flat_map(Needs::all);
        self.package.is_some()
            && !members
            && self.patch.is_none()
            && shared.chain(needs).all(Need::published)
    }
}

impl Needs {
    fn all(&self) -> impl Iterator<Item = &Need> {
        let tables = [
            &self.dependencies,
            &self.dev_dependencies,
            &self.build_dependencies,
        ];
        tables.into_iter().flat_map(BTreeMap::values)
    }
}

impl Need {
    fn published(&self) -> bool {
        match self {
            Need::Version(_) => true,
            Need::Detailed { path, git } => path.is_none() && git.is_none(),
        }
    }
}
