//! What co finds of a repository by itself.

use co_core::{
    DefaultBranch,
    GitDir,
    Home,
    NamedBy,
    Repo,
    company::{
        Either,
        Place,
    },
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
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum NotFound {
    /// Neither GitHub nor the settings hold it.
    #[error("this clone's origin names no repository")]
    NoOrigin,
    /// Two rows of the settings could hold it.
    #[error(transparent)]
    Either(#[from] Either),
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
        if let Some(place) = clone.place(places, home)? {
            return Ok(FoundRepo {
                repo: place.repo.clone(),
                main: place.default_branch(),
            });
        }
        let repo = clone.github_origin().ok_or(NotFound::NoOrigin)?;
        match clone.origin_main() {
            Some(main) => Ok(FoundRepo { repo, main }),
            None => Err(NotFound::NoMain(repo)),
        }
    }

    /// What `github` says of `repo`, which it holds; `clone` names the branch while it does not answer. What is only read may
    /// go by that, and no merge.
    pub fn asked(
        repo: &Repo,
        clone: &GitDir,
        github: &impl GitHub,
    ) -> Result<FoundRepo, NotFound> {
        let named = github.repo_default_branch(repo).inspect_err(
            |error| tracing::warn!(%repo, %error, "GitHub does not name the default branch"),
        );
        let named = named.ok().map(|name| DefaultBranch {
            name,
            by: NamedBy::GitHub,
        });
        match named.or_else(|| clone.origin_main()) {
            Some(main) => Ok(FoundRepo {
                repo: repo.clone(),
                main,
            }),
            None => Err(NotFound::NoMain(repo.clone())),
        }
    }
}
