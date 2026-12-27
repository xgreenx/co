//! Where a record holds: one repository, one project, or the company.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use thiserror::Error;

/// Each project by its folder name, with the repositories it groups, lowercased.
pub type ProjectRepos = BTreeMap<String, BTreeSet<String>>;

/// A record's folder that is no layer, by its parts joined: `the root` for the knowledge root itself.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "no layer lives at {at}: records go in projects/<project>/ or repos/<owner>/<repo>/"
)]
pub(crate) struct NoLayer {
    at: String,
}

/// Where a record holds: one repository, one project, or, for text outside the records, the company.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// One repository, `owner/repo` lowercased.
    Repo(String),
    /// One project, by its folder name.
    Project(String),
    /// Every repository.
    Company,
}

impl Scope {
    /// The scope of a record, from its folder's parts under the knowledge root.
    pub(crate) fn of(parts: &[&str]) -> Result<Scope, NoLayer> {
        match parts {
            ["projects", project] => Ok(Scope::Project((*project).to_owned())),
            ["repos", owner, repo] => {
                Ok(Scope::Repo(format!("{owner}/{repo}").to_lowercase()))
            }
            [] => Err(NoLayer {
                at: "the root".to_owned(),
            }),
            _ => Err(NoLayer {
                at: parts.join("/"),
            }),
        }
    }

    /// Lower for the narrower scope: a repository, then a project, then the company.
    pub fn rank(&self) -> u8 {
        match self {
            Scope::Repo(_) => 0,
            Scope::Project(_) => 1,
            Scope::Company => 2,
        }
    }

    /// The repositories this scope covers; none for every repository.
    fn repos(&self, projects: &ProjectRepos) -> Option<BTreeSet<String>> {
        match self {
            Scope::Repo(repo) => Some(BTreeSet::from([repo.clone()])),
            Scope::Project(project) => {
                Some(projects.get(project).cloned().unwrap_or_default())
            }
            Scope::Company => None,
        }
    }

    /// Whether the two scopes cover a repository in common.
    pub fn overlaps(&self, other: &Scope, projects: &ProjectRepos) -> bool {
        match (self.repos(projects), other.repos(projects)) {
            (Some(mine), Some(theirs)) => !mine.is_disjoint(&theirs),
            _ => true,
        }
    }
}
