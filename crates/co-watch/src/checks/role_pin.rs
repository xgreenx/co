//! Whether the commit that the roles are written from trails its branch.

use std::path::Path;

use co_core::{
    Build,
    Repo,
    RepoError,
};
use co_github::{
    GitHub,
    GitHubError,
};
use co_roles::roles::{
    Catalog,
    CatalogError,
};
use serde::Deserialize;

/// The folder of the company's tables, from the main checkout's root.
const BUILD: &str = "build";

/// The branch that `[personality]` of `roles.toml` is to follow, and how the pin is moved.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RolePin {
    /// A branch of the repository that the pin names.
    branch: String,
    /// How the pin is moved, which ends what is told.
    mend: String,
}

/// Why nobody can tell whether the pin trails.
#[derive(Debug, thiserror::Error)]
pub enum RolePinError {
    /// The roles do not read.
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    /// The pin names no repository.
    #[error(transparent)]
    Repo(#[from] RepoError),
    /// GitHub did not compare the two.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

impl RolePin {
    /// By how many commits the pin of the checkout `main` trails, and how it is moved; empty where it does not, and where
    /// the texts are the repository's own.
    pub(crate) fn trailing(
        &self,
        main: &Path,
        github: &dyn GitHub,
    ) -> Result<String, RolePinError> {
        let Some(pin) = Catalog::load(&Build::at(main.join(BUILD)))?.texts.pin else {
            return Ok(String::new());
        };
        let repo: Repo = pin.repo.parse()?;
        let RolePin { branch, mend } = self;
        Ok(match github.ahead(&repo, &pin.commit, branch)? {
            0 => String::new(),
            ahead => format!(
                "{branch} of {repo} is ahead of our pin by {ahead} commit(s): \
                 https://github.com/{repo}/compare/{}...{branch}. {mend}",
                pin.commit
            ),
        })
    }
}
