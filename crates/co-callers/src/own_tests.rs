//! The commands that run every test of a repository, read from what a commit holds: nobody has to name them.

use std::path::Path;

use co_core::RunError;
use serde::Deserialize;

use crate::{
    contracts::project::Project,
    texts::Files,
    workspaces::Workspaces,
};

/// What describes a package of JavaScript or TypeScript.
const PACKAGE: &str = "package.json";
/// Runs every test of a workspace of cargo.
const CARGO: &str = "cargo test --workspace";
/// Runs every test of a project of Foundry.
const FORGE: &str = "forge test";
/// The folders whose packages are libraries, or files of a test.
const BESIDE: [&str; 4] = ["node_modules", "test", "tests", "vendor"];
/// The folder of a project of Foundry that holds its libraries.
const LIBRARIES: &str = "lib/";
/// The lock file of each program that starts a package's scripts, and how it starts the tests.
const RUNNERS: [(&str, &str); 4] = [
    ("pnpm-lock.yaml", "pnpm test"),
    ("yarn.lock", "yarn test"),
    ("bun.lock", "bun run test"),
    ("bun.lockb", "bun run test"),
];
/// The same where no such file stands.
const NPM: &str = "npm test";
/// What the script says that `npm init` writes in place of tests.
const PLACEHOLDER: &str = "no test specified";

/// A command that runs every test of one project in a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnTests {
    /// The folder it starts in: `""` for the top one, else one that ends with `/`.
    pub folder: String,
    /// The command.
    pub command: String,
}

/// Why nobody can tell the tests of a commit.
#[derive(Debug, thiserror::Error)]
pub enum OwnTestsError {
    /// Git gave no answer.
    #[error(transparent)]
    Run(#[from] RunError),
    /// A package's file does not read.
    #[error("{path} does not read: {source}")]
    Package {
        /// The file.
        path: String,
        /// Why.
        source: serde_json::Error,
    },
}

/// What a `package.json` says of its tests.
#[derive(Deserialize)]
struct Package {
    #[serde(default)]
    scripts: Scripts,
}

#[derive(Default, Deserialize)]
struct Scripts {
    test: Option<String>,
}

impl Package {
    fn has_tests(&self) -> bool {
        let script = self.scripts.test.as_deref().unwrap_or_default();
        !script.trim().is_empty() && !script.contains(PLACEHOLDER)
    }
}

impl OwnTests {
    /// Those of the commit of `files`; none where it holds no project whose tests are known.
    pub fn of(files: &Files<'_>) -> Result<Vec<OwnTests>, OwnTestsError> {
        let paths = files.paths()?;
        let mut own = Vec::new();
        let contracts = Project::of_foundry(&paths);
        let is_own = |folder: &str| {
            let is_library = |project: &&str| {
                let within = folder.strip_prefix(*project);
                within.is_some_and(|within| within.starts_with(LIBRARIES))
            };
            !folder.split('/').any(|part| BESIDE.contains(&part))
                && !contracts.iter().any(is_library)
        };
        if let Ok(rust) = Workspaces::among(&paths) {
            let folders = rust.each.into_iter().map(|root| root.folder);
            own.extend(
                folders
                    .filter(|folder| is_own(folder))
                    .map(|folder| OwnTests {
                        folder,
                        command: CARGO.to_owned(),
                    }),
            );
        }
        own.extend(contracts.iter().map(|folder| OwnTests {
            folder: (*folder).to_owned(),
            command: FORGE.to_owned(),
        }));
        let packages = paths.iter().filter(|path| {
            path.strip_suffix(PACKAGE).is_some_and(|folder| {
                (folder.is_empty() || folder.ends_with('/')) && is_own(folder)
            })
        });
        let texts = files.texts(packages.map(String::as_str))?;
        let mut packages: Vec<(&str, &String, &String)> = texts
            .iter()
            .map(|(path, text)| {
                (path.strip_suffix(PACKAGE).unwrap_or_default(), path, text)
            })
            .collect();
        // A package comes before those below it.
        packages.sort();
        let mut tested: Vec<&str> = Vec::new();
        for (folder, path, text) in packages {
            let package: Package =
                serde_json::from_str(text).map_err(|source| OwnTestsError::Package {
                    path: path.clone(),
                    source,
                })?;
            // The script of a package stands for those of the packages below it.
            let is_below = tested.iter().any(|above| folder.starts_with(above));
            if package.has_tests() && !is_below {
                tested.push(folder);
            }
        }
        own.extend(tested.into_iter().map(|folder| OwnTests {
            folder: folder.to_owned(),
            command: OwnTests::runner(folder, &paths).to_owned(),
        }));
        Ok(own)
    }

    /// How the tests of the package in `folder` start, by the nearest lock file in it or above it.
    fn runner(folder: &str, paths: &[String]) -> &'static str {
        Path::new(folder)
            .ancestors()
            .find_map(|above| {
                let held = |lock: &str| {
                    let lock = above.join(lock);
                    paths.iter().any(|path| Path::new(path) == lock)
                };
                RUNNERS
                    .iter()
                    .find_map(|(lock, starts)| held(lock).then_some(*starts))
            })
            .unwrap_or(NPM)
    }
}
