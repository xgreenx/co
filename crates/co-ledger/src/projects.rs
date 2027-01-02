//! `projects.toml`: the repositories that make each project, and the texts from before its record.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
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

use crate::day::Day;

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

/// Each project, by its name.
#[derive(Clone, Debug, Default)]
pub struct Projects(BTreeMap<ProjectName, Project>);

/// A project.
#[derive(Clone, Debug)]
struct Project {
    /// Its repositories, as `owner/name` globs.
    repositories: Globs,
    /// What there is from before its record; none where the record holds all of it.
    earlier: Option<Earlier>,
}

/// The texts of a project that began before its record.
#[derive(Clone, Debug)]
struct Earlier {
    /// The day its record begins.
    begins: Day,
    /// The files from before it, each below the checkout or, after `~/`, below the user's home.
    files: Vec<String>,
}

/// A project as the file writes it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    /// Its repositories alone.
    Repositories(Vec<String>),
    /// Its repositories, the day its record begins and the files from before it.
    Begun(Begun),
}

/// A project that began before its record, as the file writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Begun {
    repositories: Vec<String>,
    record_begins: Day,
    earlier: Vec<String>,
}

/// Where the older answers of a project stand, in one line: the day its record begins, the files from before it to read
/// first, and those that are gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Older {
    project: ProjectName,
    begins: Day,
    there: Vec<String>,
    gone: Vec<String>,
}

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
        Projects::written(build.read(FILE)?)
    }

    /// The same; none for a company without the file.
    pub fn if_there(build: &Build) -> Result<Option<Projects>, ConfigError> {
        build
            .read_if_there(FILE)?
            .map(Projects::written)
            .transpose()
    }

    fn written(file: BTreeMap<ProjectName, Written>) -> Result<Projects, ConfigError> {
        let held = file.into_iter().map(|(name, written)| {
            let (globs, earlier) = match written {
                Written::Repositories(globs) => (globs, None),
                Written::Begun(Begun { earlier, .. }) if earlier.is_empty() => {
                    return Err(ConfigError::Empty {
                        place: format!("{FILE}: {name}: earlier"),
                    });
                }
                Written::Begun(Begun {
                    repositories,
                    record_begins: begins,
                    earlier: files,
                }) => (repositories, Some(Earlier { begins, files })),
            };
            let globs = globs.iter().map(|glob| glob.to_lowercase()).collect();
            let repositories = Globs::new(globs).map_err(|source| ConfigError::Glob {
                place: format!("{FILE}: {name}"),
                source,
            })?;
            Ok((
                name,
                Project {
                    repositories,
                    earlier,
                },
            ))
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

    /// The repositories of the project `name`, as `owner/name` globs; none where there is no such project.
    pub fn globs_of(&self, name: &ProjectName) -> &[String] {
        let project = self.0.get(name);
        project.map_or(&[], |project| &project.repositories.globs)
    }

    /// The other repositories of the projects that `repo` is part of, as far as they are named in full.
    pub fn beside(&self, repo: &Repo) -> BTreeSet<Repo> {
        let projects = self.0.values().map(|project| &project.repositories);
        let shared = projects.filter(|globs| globs.holds(repo.as_str()));
        let named = shared
            .flat_map(|globs| &globs.globs)
            .filter_map(|glob| glob.parse().ok());
        named.filter(|other| other != repo).collect()
    }

    /// Each repository that a project names in full.
    pub fn named(&self) -> BTreeSet<Repo> {
        self.globs().filter_map(|glob| glob.parse().ok()).collect()
    }

    /// The accounts of which a project names repositories by a glob, as `acme-labs` in `acme-labs/*`. A glob over accounts
    /// names none.
    pub fn owners(&self) -> BTreeSet<&str> {
        let parts = self.globs().filter_map(|glob| glob.split_once('/'));
        let is_glob = |part: &str| part.contains(['*', '?', '[', '{', '!']);
        parts
            .filter(|(owner, name)| !is_glob(owner) && is_glob(name))
            .map(|(owner, _)| owner)
            .collect()
    }

    /// The globs of all projects.
    fn globs(&self) -> impl Iterator<Item = &str> {
        let projects = self.0.values();
        projects.flat_map(|project| project.repositories.globs.iter().map(String::as_str))
    }

    /// The projects `repo` is part of.
    pub fn of_repo(&self, repo: &Repo) -> impl Iterator<Item = &ProjectName> {
        self.0
            .iter()
            .filter(|(_, project)| project.repositories.holds(repo.as_str()))
            .map(|(name, _)| name)
    }

    /// Where the older answers stand of each project that one of `repos` is part of and that began before its record, the
    /// files looked for from `build`.
    pub fn older<'r>(
        &self,
        repos: impl IntoIterator<Item = &'r Repo>,
        build: &Build,
    ) -> Result<Vec<Older>, ConfigError> {
        let repos: Vec<&Repo> = repos.into_iter().collect();
        let checkout = build.checkout();
        let mut older = Vec::new();
        for (name, project) in &self.0 {
            let Some(earlier) = &project.earlier else {
                continue;
            };
            let holds = |repo: &&Repo| project.repositories.holds(repo.as_str());
            if !repos.iter().any(holds) {
                continue;
            }
            let (mut there, mut gone) = (Vec::new(), Vec::new());
            for file in &earlier.files {
                let path = checkout.join(Build::expanded(file.clone())?);
                // One that may not be looked at is there.
                match path.try_exists() {
                    Ok(false) => gone.push(file.clone()),
                    Ok(true) | Err(_) => there.push(file.clone()),
                }
            }
            older.push(Older {
                project: name.clone(),
                begins: earlier.begins,
                there,
                gone,
            });
        }
        Ok(older)
    }
}

impl fmt::Display for Older {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Older {
            project,
            begins,
            there,
            gone,
        } = self;
        write!(
            f,
            "{project} began before its record, which begins {begins}"
        )?;
        if !there.is_empty() {
            write!(f, "; read first: {}", there.join(", "))?;
        }
        if !gone.is_empty() {
            write!(f, "; gone: {}", gone.join(", "))?;
        }
        Ok(())
    }
}
