//! The repository of the folder a gh call runs in: what git's remotes there name for a read, what gh answers for a write.

use std::sync::LazyLock;

use co_core::{Repo, pattern};
use regex::Regex;

use super::{Shim, ShimEnv, ShimError};

/// A remote's URL of a repository on GitHub, in each form git takes.
static REMOTE: LazyLock<Regex> = pattern!(
    r"^(?i:https://(?:[^/@]*@)?github\.com/|ssh://git@github\.com(?::22)?/|git@github\.com:)([\w.-]+/[\w.-]+?)(?:\.git)?/?$"
);

/// What git's config says of a folder's remotes: the lines of `git config --get-regexp`, each a key and its value.
struct Remotes<'a>(&'a str);

impl Remotes<'_> {
    /// The keys that name a remote's repository, and the one gh keeps the owner's choice between remotes in.
    const KEYS: &str = r"^remote\..*\.(url|gh-resolved)$";
    /// gh's mark on a remote chosen itself; any other value names another repository.
    const CHOSEN: &str = "base";

    /// The one repository all remotes name; none where they name several, a place off GitHub, or gh was told to take
    /// another.
    fn repo(&self) -> Option<Repo> {
        let mut one: Option<Repo> = None;
        for line in self.0.lines() {
            let (key, value) = line.split_once(' ')?;
            if key.ends_with(".gh-resolved") {
                if value != Self::CHOSEN {
                    return None;
                }
                continue;
            }
            let named: Repo = REMOTE.captures(value)?[1].parse().ok()?;
            if one.as_ref().is_some_and(|one| *one != named) {
                return None;
            }
            one = Some(named);
        }
        one
    }
}

impl Shim<'_> {
    /// The one repository git's remotes name in this folder; after a rename they may still hold the old name.
    pub(super) fn remotes_repo(&self) -> Option<Repo> {
        let config = ["git", "config", "--get-regexp", Remotes::KEYS].map(str::to_owned);
        let done = self.run(config, Some(self.cwd)).ok()?;
        Remotes(&String::from_utf8_lossy(&done.stdout)).repo()
    }

    /// The repository gh takes a call's from in this folder, by its name now: gh is asked, on the owner's login.
    pub(crate) fn folder_repo(&self) -> Result<String, ShimError> {
        let owner = self.env.clone().for_gh(None);
        let argv = [
            self.real,
            "repo",
            "view",
            "--json",
            "nameWithOwner",
            "--jq",
            ".nameWithOwner",
        ]
        .map(str::to_owned);
        let done = Shim { env: &owner, ..*self }.run(argv, Some(self.cwd))?.checked()?;
        let repo = String::from_utf8_lossy(&done.stdout).trim().to_lowercase();
        if repo.is_empty() {
            return Err(ShimError::NoFolderRepo(self.cwd.to_owned()));
        }
        Ok(repo)
    }
}
