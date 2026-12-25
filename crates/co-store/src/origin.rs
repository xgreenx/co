//! The address the task store and the main branch travel by: the company's repository, as its settings name it. The
//! checkout's `origin` has to name the same repository, so a push goes nowhere a changed `origin` points.

use co_core::company::REPOSITORY;
use co_core::{Refuses, Repo};
use thiserror::Error;

/// git's settings that put another address in place of one a push or a fetch names: a rewrite of its start, or a
/// remote of that name.
pub const REWRITES: &str = r"^(url\..*\.(push)?insteadof|remote\..*\.(push)?url)$";

/// The address a push or a fetch of the company's repository goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    address: String,
}

/// Why nothing travels.
#[derive(Debug, Error)]
pub enum OriginError {
    /// The checkout's `origin` names another repository than the settings do.
    #[error(
        "origin is {named}, but the company's settings name {address}: nothing goes there. In the main checkout, \
         `git remote set-url origin {address}` sets it back; `git remote` or `git config` in a worktree changes it \
         for every worktree of the checkout"
    )]
    Elsewhere {
        /// The address `origin` names.
        named: String,
        /// The address the settings name.
        address: String,
    },
    /// A setting of git's sends the settings' address elsewhere.
    #[error(
        "git's setting {key} = {value} sends {address} elsewhere: nothing goes there. `git config --unset {key}` in \
         the main checkout takes it away; `git config` in a worktree writes it for every worktree of the checkout"
    )]
    Rewritten {
        /// The setting.
        key: String,
        /// The start of an address it takes the place of.
        value: String,
        /// The address the settings name.
        address: String,
    },
}

impl Origin {
    /// The company's repository on GitHub, as its settings name it.
    pub fn company() -> Origin {
        Origin::at(format!("https://github.com/{REPOSITORY}.git"))
    }

    /// The repository at `address`.
    pub fn at(address: impl Into<String>) -> Origin {
        Origin {
            address: address.into(),
        }
    }

    /// The address, where `named`, the one the checkout's `origin` gives, names the same repository: on GitHub in any
    /// of the ways git writes it, elsewhere letter for letter.
    pub fn checked(&self, named: &str) -> Result<&str, OriginError> {
        match Origin::repository(named) == Origin::repository(&self.address) {
            true => Ok(&self.address),
            false => Err(OriginError::Elsewhere {
                named: named.to_owned(),
                address: self.address.clone(),
            }),
        }
    }

    /// The address, where none of `rewrites`, the settings that `git config -z --show-scope --get-regexp` lists for
    /// [`REWRITES`], sends it elsewhere from the repository's own settings: a `url.<base>.insteadOf` or
    /// `url.<base>.pushInsteadOf` whose value begins it, or a remote named as the address, whose `url` or `pushurl` git
    /// would take in its place. The repository's settings are those a `git config` in any of its worktrees writes; the
    /// user's, the system's and a command's own stand.
    pub fn unrewritten(&self, rewrites: &str) -> Result<&str, OriginError> {
        let mut fields = rewrites.split('\0');
        let mut taken = None;
        while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
            let Some((key, value)) = entry.split_once('\n') else {
                continue;
            };
            let own = matches!(scope, "local" | "worktree");
            let elsewhere = match key.strip_prefix("remote.") {
                Some(remote) => remote.rsplit_once('.').is_some_and(|(name, _)| name == self.address),
                None => self.address.starts_with(value),
            };
            if own && elsewhere {
                taken = Some((key, value));
                break;
            }
        }
        match taken {
            None => Ok(&self.address),
            Some((key, value)) => Err(OriginError::Rewritten {
                key: key.to_owned(),
                value: value.to_owned(),
                address: self.address.clone(),
            }),
        }
    }

    /// The repository on GitHub that `address` names, else the address as it is.
    fn repository(address: &str) -> Result<Repo, &str> {
        Repo::of_remote(address).ok_or(address.trim())
    }
}

impl Refuses for OriginError {}
