//! `projects.toml`: the repositories that make each project.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Build,
    ConfigError,
    Globs,
    Repo,
};
use serde::{
    Deserialize,
    Serialize,
};

/// The file's name in the build folder.
const FILE: &str = "projects.toml";

/// A project's name: lowercase letters, digits, hyphens and dots.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProjectName(String);

/// A text that is no project's name.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no project's name: lowercase letters, digits, hyphens and dots")]
pub struct ProjectNameError(String);

/// Each project with its repositories, as `owner/name` globs.
#[derive(Clone, Debug, Default)]
pub struct Projects(BTreeMap<ProjectName, Globs>);

co_core::checked_text!(
    ProjectName,
    |text| {
        let spelt = |c: char| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.'
        };
        !text.is_empty() && text.chars().all(spelt)
    },
    ProjectNameError,
    ProjectNameError
);

impl Projects {
    /// The projects in `build`, whose globs are held in lowercase, as [`Repo`] holds a repository.
    pub fn of(build: &Build) -> Result<Projects, ConfigError> {
        let file: BTreeMap<ProjectName, Vec<String>> = build.read(FILE)?;
        let held = file.into_iter().map(|(project, globs)| {
            let globs = globs.iter().map(|glob| glob.to_lowercase()).collect();
            let globs = Globs::new(globs).map_err(|source| ConfigError::Glob {
                place: format!("{FILE}: {project}"),
                source,
            })?;
            Ok((project, globs))
        });
        held.collect::<Result<_, _>>().map(Projects)
    }

    /// Whether there is a project `name`.
    pub fn has(&self, name: &ProjectName) -> bool {
        self.0.contains_key(name)
    }

    /// The projects' names, in the alphabet's order.
    pub fn names(&self) -> impl Iterator<Item = &ProjectName> {
        self.0.keys()
    }

    /// The other repositories of the projects that `repo` is part of, as far as they are named in full.
    pub fn beside(&self, repo: &Repo) -> BTreeSet<Repo> {
        let shared = self.0.values().filter(|globs| globs.holds(repo.as_str()));
        let named = shared
            .flat_map(|globs| &globs.globs)
            .filter_map(|glob| glob.parse().ok());
        named.filter(|other| other != repo).collect()
    }

    /// The projects `repo` is part of.
    pub fn of_repo(&self, repo: &Repo) -> impl Iterator<Item = &ProjectName> {
        self.0
            .iter()
            .filter(|(_, globs)| globs.holds(repo.as_str()))
            .map(|(name, _)| name)
    }
}
