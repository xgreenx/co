//! The address the task store and the main branch travel by: the company's repository, as its settings name it. The
//! checkout's `origin` has to name the same repository, so a push goes nowhere a changed `origin` points. Where the settings
//! name none, nothing travels.

use std::ffi::OsStr;

use co_core::{
    Done,
    Env,
    Refuses,
    Repo,
    company::{
        REPOSITORY,
        remote,
    },
};
use thiserror::Error;

/// git's settings that put another address in place of one a push or a fetch names: a rewrite of its start, or a
/// remote's addresses.
const REWRITES: &str = r"^(url\..*\.(push)?insteadof|remote\..*\.(push)?url)$";

/// The schemes that carry a push unencrypted, the helper's token with it.
const PLAIN: [&str; 2] = ["http://", "git://"];

/// The variable that names the company's address in a build with the `named-origin` feature.
pub const NAMED: &str = "CO_ORIGIN";

/// The address a push or a fetch of the company's repository goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The repository's address, which `origin` has to name.
    address: String,
    /// Where a push or a fetch goes: the address, or in a build with the `named-origin` feature the place [`NAMED`]
    /// gives.
    way: String,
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
    /// A setting of git's sends the settings' address to another repository, or over an unencrypted way.
    #[error(
        "git's setting {key} sends {address} to {to}, another repository or an unencrypted way: nothing goes there. `git config --unset \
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
    /// The company's repository on GitHub, as its settings name it, none where they name none; in a build with the `named-origin` feature, reached
    /// at the place `env`'s [`NAMED`] holds where it is set.
    pub fn company(env: &Env) -> Option<Origin> {
        if !remote() {
            return None;
        }
        let company = Origin::at(format!("https://github.com/{REPOSITORY}.git"));
        let named = env
            .0
            .get(OsStr::new(NAMED))
            .filter(|_| cfg!(feature = "named-origin"));
        Some(match named {
            Some(way) => Origin {
                way: way.to_string_lossy().into_owned(),
                ..company
            },
            None => company,
        })
    }

    /// The repository at `address`, reached there.
    pub fn at(address: impl Into<String>) -> Origin {
        let address = address.into();
        Origin {
            way: address.clone(),
            address,
        }
    }

    /// The address, where the checkout whose git `run` starts names the same repository as its `origin`, written before any
    /// `insteadOf`, and no setting of git's sends the address elsewhere.
    pub fn of_checkout<E: From<OriginError>>(
        &self,
        run: impl Fn(&[&str]) -> Result<Done, E>,
    ) -> Result<&str, E> {
        let named = run(&["config", "--get", "remote.origin.url"])?.stdout;
        self.checked(&String::from_utf8_lossy(&named))?;
        let settings = run(&["config", "-z", "--get-regexp", REWRITES])?.stdout;
        Ok(self.unrewritten(&String::from_utf8_lossy(&settings))?)
    }

    /// The address, where `named`, the one the checkout's `origin` gives, names the same repository: on GitHub in any
    /// of the ways git writes it, elsewhere letter for letter.
    pub fn checked(&self, named: &str) -> Result<&str, OriginError> {
        match Origin::repository(named) == Origin::repository(&self.address) {
            true => Ok(&self.way),
            false => Err(OriginError::Elsewhere {
                named: match named.trim() {
                    "" => "missing".to_owned(),
                    named => named.to_owned(),
                },
                address: self.address.clone(),
            }),
        }
    }

    /// The address, where each place git fetches or pushes it at by `settings`, what `git config -z --get-regexp` lists
    /// for `REWRITES` in every scope, names the same repository over an encrypted way. A remote named as the address goes
    /// to its `pushurl`s and `url`s; each of those, and the longest `url.<base>.pushInsteadOf` and `url.<base>.insteadOf`
    /// that begin it, every one of that length, are judged.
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
                        .is_some_and(|(name, var)| {
                            name == self.way && var.eq_ignore_ascii_case(kind)
                        })
                })
                .map(|&(key, value)| (value, Some(key)))
                .collect()
        };
        let mut targets = remote("pushurl");
        targets.extend(remote("url"));
        if targets.is_empty() {
            targets.push((self.way.as_str(), None));
        }
        for (target, by) in targets {
            // Of rewrites equally long git takes the first in the order its settings list them: each has to lead home.
            let rewrites = |kind: &str| -> Vec<(String, Option<&str>)> {
                let matching: Vec<_> = settings
                    .iter()
                    .filter_map(|&(key, value)| {
                        let (base, var) = key.strip_prefix("url.")?.rsplit_once('.')?;
                        (var.eq_ignore_ascii_case(kind) && target.starts_with(value))
                            .then_some((key, base, value))
                    })
                    .collect();
                let longest = matching.iter().map(|(_, _, value)| value.len()).max();
                matching
                    .into_iter()
                    .filter(|(_, _, value)| Some(value.len()) == longest)
                    .map(|(key, base, value)| {
                        (format!("{base}{}", &target[value.len()..]), Some(key))
                    })
                    .collect()
            };
            // A fetch and a push take different ones: every way either takes has to lead home.
            let mut ways = vec![(target.to_owned(), by)];
            ways.extend(rewrites("pushinsteadof"));
            ways.extend(rewrites("insteadof"));
            for (to, key) in ways {
                let scheme = to.to_ascii_lowercase();
                let plain = PLAIN.iter().any(|plain| scheme.starts_with(plain));
                let elsewhere = Origin::repository(&to) != Origin::repository(&self.way);
                if let Some(key) = key.filter(|_| plain || elsewhere) {
                    return Err(OriginError::Rewritten {
                        key: key.to_owned(),
                        to,
                        address: self.way.clone(),
                    });
                }
            }
        }
        Ok(&self.way)
    }

    /// The repository on GitHub that `address` names, else the address as it is.
    fn repository(address: &str) -> Result<Repo, &str> {
        Repo::of_remote(address).ok_or(address.trim())
    }
}

impl Refuses for OriginError {}
