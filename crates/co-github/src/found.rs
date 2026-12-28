//! What co finds of a repository by itself.

use co_core::{
    DefaultBranch,
    GitDir,
    Home,
    NamedBy,
    Repo,
    company::Place,
};
use thiserror::Error;

use crate::GitHub;

/// What co finds of the repository of a clone, without a setting made for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundRepo {
    /// Its name: the one of its origin at GitHub, or `this.computer/<name>`.
    pub repo: Repo,
    /// Its default branch.
    pub main: DefaultBranch,
}

/// Why nothing is found of a clone's repository.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum NotFound {
    /// Neither GitHub nor the settings hold it.
    #[error("this clone's origin names no repository")]
    NoOrigin,
    /// Nobody names its default branch.
    #[error(
        "this clone of {0} does not know the default branch of its origin: `git remote set-head origin -a` asks for it"
    )]
    NoMain(Repo),
}

impl FoundRepo {
    /// What the settings and the clone itself say, with no call to anybody: that of `places` which `clone` is one of, else
    /// the repository of its origin.
    pub fn in_clone(
        clone: &GitDir,
        places: &[Place],
        home: &Home,
    ) -> Result<FoundRepo, NotFound> {
        FoundRepo::named(clone, places, home, |_| None)
    }

    /// The same, where GitHub names the branch of a repository that it holds; the clone does while it does not answer. What
    /// is only read may go by that, and no merge.
    pub fn asked(
        clone: &GitDir,
        places: &[Place],
        home: &Home,
        github: &impl GitHub,
    ) -> Result<FoundRepo, NotFound> {
        FoundRepo::named(clone, places, home, |repo| {
            let named = github.repo_default_branch(repo);
            let named = named.inspect_err(
                |error| tracing::warn!(%repo, %error, "GitHub does not name the default branch"),
            );
            named.ok().map(|name| DefaultBranch {
                name,
                by: NamedBy::GitHub,
            })
        })
    }

    fn named(
        clone: &GitDir,
        places: &[Place],
        home: &Home,
        by_host: impl FnOnce(&Repo) -> Option<DefaultBranch>,
    ) -> Result<FoundRepo, NotFound> {
        if let Some(place) = places.iter().find(|place| place.holds(clone, home)) {
            return Ok(FoundRepo {
                repo: place.repo.clone(),
                main: place.default_branch(),
            });
        }
        let repo = clone.origin().ok_or(NotFound::NoOrigin)?;
        match by_host(&repo).or_else(|| clone.origin_main()) {
            Some(main) => Ok(FoundRepo { repo, main }),
            None => Err(NotFound::NoMain(repo)),
        }
    }
}
