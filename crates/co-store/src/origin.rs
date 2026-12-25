//! The address the task store and the main branch travel by: the company's repository, as its settings name it. The
//! checkout's `origin` has to name the same repository, so a push goes nowhere a changed `origin` points.

use co_core::Repo;
use co_core::company::REPOSITORY;
use thiserror::Error;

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

    /// The repository on GitHub that `address` names, else the address as it is.
    fn repository(address: &str) -> Result<Repo, &str> {
        Repo::of_remote(address).ok_or(address.trim())
    }
}
