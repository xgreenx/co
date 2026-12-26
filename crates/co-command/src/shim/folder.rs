//! The repository of the folder a gh call runs in: what git's remotes there name for a read, what gh answers for a
//! write.

use std::iter;

use co_core::{
    Done,
    Repo,
};
use co_github::LoginFile as _;

use super::{
    GhCall,
    Shim,
    ShimEnv,
    ShimError,
};
use crate::reads::{
    Here,
    NUMBER,
};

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
            let named = Repo::of_remote(value)?;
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
    pub(crate) fn remotes_repo(&self) -> Option<Repo> {
        let config = ["git", "config", "--get-regexp", Remotes::KEYS].map(str::to_owned);
        let done = self.run(config, Some(self.cwd)).ok()?;
        Remotes(&String::from_utf8_lossy(&done.stdout)).repo()
    }

    /// `argv` run in this folder with gh on the owner's login.
    pub(crate) fn run_as_owner(
        &self,
        argv: impl IntoIterator<Item = String>,
    ) -> Result<Done, ShimError> {
        let owner = self.env.clone().for_gh(None);
        Shim {
            env: &owner,
            ..*self
        }
        .run(argv, Some(self.cwd))
    }

    /// The repository `call` is on: the one it names, else this folder's; none where neither tells.
    pub(crate) fn repo_of(&self, call: GhCall<'_>) -> Option<String> {
        call.repo(self.env).or_else(|| self.folder_repo().ok())
    }

    /// The repository gh takes a call's from in this folder, by its name now: gh is asked, on the owner's login.
    /// Where that login is closed, git's remotes tell it.
    pub(crate) fn folder_repo(&self) -> Result<String, ShimError> {
        if self.env.login_closed() {
            let repo = self.remotes_repo().map(String::from);
            return repo.ok_or_else(|| ShimError::NoFolderRepo(self.cwd.to_owned()));
        }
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
        let done = self.run_as_owner(argv)?.checked()?;
        let repo = String::from_utf8_lossy(&done.stdout).trim().to_lowercase();
        if repo.is_empty() {
            return Err(ShimError::NoFolderRepo(self.cwd.to_owned()));
        }
        Ok(repo)
    }
}

impl Shim<'_> {
    /// The line that git answers `args` with in this folder; none where it says nothing.
    fn git_says(&self, args: &[&str]) -> Option<String> {
        let argv = iter::once("git")
            .chain(args.iter().copied())
            .map(str::to_owned);
        let done = self.run(argv, Some(self.cwd)).ok()?.checked().ok()?;
        Some(String::from_utf8_lossy(&done.stdout).trim().to_owned())
            .filter(|line| !line.is_empty())
    }
}

impl Here for Shim<'_> {
    fn repo(&self) -> Option<Repo> {
        match self.env.set("GH_REPO") {
            Some(named) => GhCall::named(&named),
            None => self.remotes_repo(),
        }
    }

    fn branch(&self) -> Option<String> {
        // gh would take a branch that is called by a number for the pull request of that number.
        let branch = self.git_says(&["symbolic-ref", "--short", "HEAD"]);
        let branch = branch.filter(|branch| !NUMBER.is_match(branch))?;
        // As gh has it: the branch of a pull request from elsewhere is set to its number, any other to its own name.
        let Some(merges) =
            self.git_says(&["config", "--get", &format!("branch.{branch}.merge")])
        else {
            return Some(branch);
        };
        let number = merges
            .strip_prefix("refs/pull/")
            .and_then(|rest| rest.strip_suffix("/head"));
        match number {
            Some(number) => Some(number.to_owned()),
            None => (merges.strip_prefix("refs/heads/") == Some(branch.as_str()))
                .then_some(branch),
        }
    }
}
