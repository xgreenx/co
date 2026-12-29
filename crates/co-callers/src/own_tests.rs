//! The commands that run every test of a repository, read from what a commit holds: nobody has to name them.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::Path,
};

use co_core::{
    RunError,
    TestCommand,
    TestLanguage,
};
use serde::Deserialize;

use crate::{
    contracts::project::Project,
    texts::Files,
    workspaces::Workspaces,
};

/// What describes a package of JavaScript or TypeScript.
const PACKAGE: &str = "package.json";
/// The option with which cargo takes every crate of a workspace.
const WORKSPACE: &str = "--workspace";
/// The folder of the packages that a project installs.
const INSTALLED: &str = "node_modules";
/// The folders whose packages are libraries, or files of a test.
const BESIDE: [&str; 4] = [INSTALLED, "test", "tests", "vendor"];
/// The folder of a project of Foundry that holds its libraries.
const LIBRARIES: &str = "lib/";
/// The lock file of each program that starts a package's scripts, and how it starts the tests.
const RUNNERS: [(&str, TestCommand); 6] = [
    ("pnpm-lock.yaml", TestCommand::Pnpm),
    ("yarn.lock", TestCommand::Yarn),
    ("bun.lock", TestCommand::Bun),
    ("bun.lockb", TestCommand::Bun),
    ("package-lock.json", TestCommand::Npm),
    ("npm-shrinkwrap.json", TestCommand::Npm),
];
/// What the script says that `npm init` writes in place of tests.
const PLACEHOLDER: &str = "no test specified";

/// What names packages of Python alone: a builder of documentation has one too, without a test.
const REQUIREMENTS: &str = "requirements.txt";

/// The files that describe a project whose tests nobody runs by one known command, each with its language.
const UNKNOWN: [(&str, TestLanguage); 10] = [
    ("pyproject.toml", TestLanguage::Python),
    ("setup.py", TestLanguage::Python),
    (REQUIREMENTS, TestLanguage::Python),
    ("go.mod", TestLanguage::Go),
    ("Gemfile", TestLanguage::Ruby),
    ("pom.xml", TestLanguage::Java),
    ("build.gradle", TestLanguage::Java),
    ("build.gradle.kts", TestLanguage::Java),
    ("mix.exs", TestLanguage::Elixir),
    ("composer.json", TestLanguage::Php),
];

/// The projects of a commit, by how their tests run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoundTests {
    /// The commands that are known.
    pub own: Vec<OwnTests>,
    /// The projects that have none, by the folder, as [`OwnTests::folder`] has one, and the language, each with the file that
    /// describes it.
    pub unknown: BTreeMap<(String, TestLanguage), String>,
    /// The files that name packages of Python in a folder without a test of Python, below no other project of that language.
    pub untested: BTreeSet<String>,
    /// The projects below a folder of tests or of what others wrote, each by its folder and language.
    pub beside: BTreeSet<(String, TestLanguage)>,
}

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
    /// Those of the commit of `files`.
    pub fn of(files: &Files<'_>) -> Result<FoundTests, OwnTestsError> {
        let paths = files.paths()?;
        let mut own = Vec::new();
        let contracts = Project::of_foundry(&paths);
        let is_library = |folder: &str| {
            contracts.iter().any(|project| {
                let within = folder.strip_prefix(*project);
                within.is_some_and(|within| within.starts_with(LIBRARIES))
            })
        };
        let has_part = |folder: &str, parts: &[&str]| {
            folder.split('/').any(|part| parts.contains(&part))
        };
        let is_own = |folder: &str| !has_part(folder, &BESIDE) && !is_library(folder);
        let mut beside = BTreeSet::new();
        if let Ok(rust) = Workspaces::among(&paths) {
            for root in rust.each {
                if is_own(&root.folder) {
                    own.push(OwnTests {
                        folder: root.folder,
                        command: format!("{} {WORKSPACE}", TestCommand::Cargo.words()),
                    });
                } else {
                    beside.insert((root.folder, TestLanguage::Rust));
                }
            }
        }
        own.extend(contracts.iter().map(|folder| OwnTests {
            folder: (*folder).to_owned(),
            command: TestCommand::Forge.words().to_owned(),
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
            command: OwnTests::runner(folder, &paths).words().to_owned(),
        }));
        let mut unknown: BTreeMap<(String, TestLanguage), String> = BTreeMap::new();
        let mut untested = BTreeSet::new();
        for path in &paths {
            let at = path.rfind('/').map_or(0, |at| at + 1);
            let (folder, name) = path.split_at(at);
            let described = UNKNOWN.iter().find(|(file, _)| *file == name);
            match described {
                Some((REQUIREMENTS, _))
                    if is_own(folder) && !OwnTests::has_python(folder, &paths) =>
                {
                    untested.insert(path.clone());
                }
                Some((_, language)) if is_own(folder) => {
                    unknown.insert((folder.to_owned(), *language), name.to_owned());
                }
                None if name != PACKAGE => {}
                _ => {
                    let language =
                        described.map_or(TestLanguage::JavaScript, |(_, own)| *own);
                    beside.insert((folder.to_owned(), language));
                }
            }
        }
        beside.retain(|(folder, _)| {
            has_part(folder, &BESIDE)
                && !has_part(folder, &[INSTALLED])
                && !is_library(folder)
        });
        let mut above: BTreeMap<TestLanguage, Option<String>> = BTreeMap::new();
        unknown.retain(|(folder, language), _| {
            OwnTests::is_top(folder, above.entry(*language).or_default())
        });
        untested.retain(|path| {
            let mut python = unknown
                .keys()
                .filter(|(_, language)| *language == TestLanguage::Python);
            !python.any(|(folder, _)| path.starts_with(folder))
        });
        let mut above = None;
        beside.retain(|(folder, _)| OwnTests::is_top(folder, &mut above));
        Ok(FoundTests {
            own,
            unknown,
            untested,
            beside,
        })
    }

    /// Whether a test of Python stands in `folder` or below it, by the names that its runners look for. What was installed
    /// there counts for nothing.
    fn has_python(folder: &str, paths: &[String]) -> bool {
        paths.iter().any(|path| {
            let within = path.strip_prefix(folder).unwrap_or_default();
            let (above, name) = within.rsplit_once('/').unwrap_or(("", within));
            let test = name.strip_suffix(".py");
            let is_test = test
                .is_some_and(|name| name.starts_with("test") || name.ends_with("_test"));
            is_test
                && !above
                    .split('/')
                    .any(|part| [INSTALLED, "vendor"].contains(&part))
        })
    }

    /// Whether `folder` lies below no other earlier one; `last` is the last that did. A folder comes before those below it.
    fn is_top(folder: &str, last: &mut Option<String>) -> bool {
        let is_below = last
            .as_ref()
            .is_some_and(|top| folder != top && folder.starts_with(top));
        if !is_below {
            *last = Some(folder.to_owned());
        }
        !is_below
    }

    /// How the tests of the package in `folder` start, by the nearest lock file in it or above it; by npm without one.
    fn runner(folder: &str, paths: &[String]) -> TestCommand {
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
            .unwrap_or(TestCommand::Npm)
    }
}
