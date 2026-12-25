//! The address the task store and the main branch travel by: the company's repository, as its settings name it. The
//! checkout's `origin` has to name the same repository, so a push goes nowhere a changed `origin` points.

use co_core::Repo;
use co_core::company::REPOSITORY;
use thiserror::Error;

/// git's settings that put another address in place of one a push or a fetch names: a rewrite of its start, or a
/// remote's addresses.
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
    /// A setting of git's sends the settings' address to another repository.
    #[error(
        "git's setting {key} sends {address} to {to}, another repository: nothing goes there. `git config --unset \
         {key}` where `git config --show-origin --get-regexp` finds it takes it away"
    )]
    Rewritten {
        /// The setting.
        key: String,
        /// Where git takes the address.
        to: String,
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

    /// The address, where each place git pushes it to by `settings`, what `git config -z --get-regexp` lists for
    /// [`REWRITES`] in every scope, names the same repository. A remote named as the address goes to its `pushurl`s,
    /// else its `url`s; each takes the longest `url.<base>.pushInsteadOf` that begins it, every one of that length judged,, a `pushurl` or a `url` with
    /// none the longest `url.<base>.insteadOf`, as git takes them.
    pub fn unrewritten(&self, settings: &str) -> Result<&str, OriginError> {
        let settings: Vec<(&str, &str)> = settings
            .split('\0')
            .filter_map(|entry| entry.split_once('\n'))
            .collect();
        let remote = |kind: &str| -> Vec<(&str, Option<&str>)> {
            settings
                .iter()
                .filter(|(key, _)| {
                    key.strip_prefix("remote.")
                        .and_then(|remote| remote.rsplit_once('.'))
                        .is_some_and(|(name, var)| name == self.address && var.eq_ignore_ascii_case(kind))
                })
                .map(|&(key, value)| (value, Some(key)))
                .collect()
        };
        let pushurls = remote("pushurl");
        let (targets, pushed) = match pushurls.is_empty() {
            false => (pushurls, false),
            true => match remote("url") {
                urls if urls.is_empty() => (vec![(self.address.as_str(), None)], true),
                urls => (urls, true),
            },
        };
        for (target, by) in targets {
            // Of rewrites equally long, which git takes depends on its version: each of them has to lead home.
            let rewrites = |kind: &str| -> Vec<(&str, &str, &str)> {
                let matching: Vec<_> = settings
                    .iter()
                    .filter_map(|&(key, value)| {
                        let (base, var) = key.strip_prefix("url.")?.rsplit_once('.')?;
                        (var.eq_ignore_ascii_case(kind) && target.starts_with(value)).then_some((key, base, value))
                    })
                    .collect();
                let longest = matching.iter().map(|(_, _, value)| value.len()).max();
                matching
                    .into_iter()
                    .filter(|(_, _, value)| Some(value.len()) == longest)
                    .collect()
            };
            let pushing = if pushed { rewrites("pushinsteadof") } else { Vec::new() };
            let taken = if pushing.is_empty() {
                rewrites("insteadof")
            } else {
                pushing
            };
            let ways: Vec<(String, Option<&str>)> = match taken.is_empty() {
                true => vec![(target.to_owned(), by)],
                false => taken
                    .into_iter()
                    .map(|(key, base, value)| (format!("{base}{}", &target[value.len()..]), Some(key)))
                    .collect(),
            };
            for (to, key) in ways {
                if let Some(key) = key.filter(|_| Origin::repository(&to) != Origin::repository(&self.address)) {
                    return Err(OriginError::Rewritten {
                        key: key.to_owned(),
                        to,
                        address: self.address.clone(),
                    });
                }
            }
        }
        Ok(&self.address)
    }

    /// The repository on GitHub that `address` names, else the address as it is.
    fn repository(address: &str) -> Result<Repo, &str> {
        Repo::of_remote(address).ok_or(address.trim())
    }
}
