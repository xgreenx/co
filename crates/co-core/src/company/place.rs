//! The repositories that stand on this computer alone, whose reviewed changes co merges itself.

use std::{
    os::unix::ffi::OsStrExt as _,
    path::PathBuf,
};

use serde::Deserialize;
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use super::Text;
use crate::{
    DefaultBranch,
    GitDir,
    Home,
    NamedBy,
    Repo,
};

/// Whose every repository here is, as a login at GitHub would be: none there holds a dot, so no request, event or merge
/// there is ever such a repository's.
const COMPUTER: &str = "this.computer";

/// A repository that no server holds: the company's own where the settings name none on GitHub, and each `[[repository]]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// Its name, `this.computer/shop`, by which records name it for good.
    pub repo: Repo,
    /// Its checkout, below the home folder.
    pub checkout: String,
    /// The branch that its changes go into.
    pub main: String,
}

impl Place {
    /// The name of the repository that stands in a folder called `folder`: `this.computer/my-shop` for `my shop`.
    pub fn named(folder: &str) -> String {
        let name = folder.chars().map(|c| match c {
            c if c.is_ascii_alphanumeric() || "._-".contains(c) => c,
            _ => '-',
        });
        format!("{COMPUTER}/{}", name.collect::<String>())
    }

    /// Its checkout.
    pub fn folder(&self, home: &Home) -> PathBuf {
        home.path().join(&self.checkout)
    }

    /// Its default branch, as the settings name it.
    pub fn default_branch(&self) -> DefaultBranch {
        DefaultBranch {
            name: self.main.clone(),
            by: NamedBy::Settings,
        }
    }

    /// The full name of its main branch.
    pub fn main_ref(&self) -> String {
        self.default_branch().in_clone()
    }
}

/// Two rows of `[[repository]]` have checkouts of one origin, and a clone of that origin may be of either.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error(
    "this clone's origin is that of {0} and of {1}: clone the folder of the one you mean"
)]
pub struct Either(pub Repo, pub Repo);

impl GitDir {
    /// That of `places`, below `home`, which it is a checkout or a clone of. A clone of one's folder is of that one; a clone
    /// of the same origin is of the only one that has it.
    pub fn place<'p>(
        &self,
        places: &'p [Place],
        home: &Home,
    ) -> Result<Option<&'p Place>, Either> {
        let checkouts = places
            .iter()
            .filter_map(|place| Some((place, GitDir::of(&place.folder(home))?)));
        let mut shared = Vec::new();
        for (place, checkout) in checkouts {
            if self.is_from(&checkout) {
                return Ok(Some(place));
            }
            if self.shares_origin(&checkout) {
                shared.push(place);
            }
        }
        match shared.as_slice() {
            [first, second, ..] => Err(Either(first.repo.clone(), second.repo.clone())),
            one => Ok(one.first().copied()),
        }
    }

    /// The repository that it is a checkout of: that of `places`, else the one of its origin at GitHub. None where neither
    /// tells it, or two of `places` could be it.
    pub fn repository(&self, places: &[Place], home: &Home) -> Option<Repo> {
        let place = self.place(places, home).ok()?;
        place
            .map(|place| place.repo.clone())
            .or_else(|| self.github_origin())
    }

    /// The name of this clone alone, by the path of its git folder: each of its work trees has it, no other clone does, and one
    /// that moves gets another.
    pub fn own_name(&self) -> Repo {
        let common = self.common.canonicalize();
        let common = common.as_deref().unwrap_or(&self.common);
        let digest = hex::encode(Sha256::digest(common.as_os_str().as_bytes()));
        Repo::of_clone(&digest[..16])
    }
}

/// `[[repository]]`: a project of the company's that stands on this computer.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    name: Text,
    checkout: Text,
    main: Text,
}

/// Every `[[repository]]`, each name once.
#[derive(Default, Deserialize)]
#[serde(try_from = "Vec<Row>")]
pub(crate) struct Rows(pub(crate) Vec<Place>);

/// Why the settings name no repository of this computer.
#[derive(Debug, Error)]
pub(crate) enum NoPlace {
    /// GitHub could hold one of that name, and then two would move its main branch.
    #[error(
        "`[[repository]]` names {0}: a repository of this computer is `{COMPUTER}/<name>`, of letters, digits, `.`, `_` and `-`"
    )]
    Name(String),
    /// The name stands twice.
    #[error("`[[repository]]` names {0} twice")]
    Twice(Repo),
}

impl TryFrom<Vec<Row>> for Rows {
    type Error = NoPlace;

    fn try_from(rows: Vec<Row>) -> Result<Rows, NoPlace> {
        let mut places: Vec<Place> = Vec::new();
        for Row {
            name,
            checkout,
            main,
        } in rows
        {
            let repo = name.0.parse::<Repo>().ok();
            let repo = repo.filter(|repo| repo.owner() == COMPUTER);
            let repo = repo.ok_or(NoPlace::Name(name.0))?;
            if places.iter().any(|place| place.repo == repo) {
                return Err(NoPlace::Twice(repo));
            }
            places.push(Place {
                repo,
                checkout: checkout.0,
                main: main.0,
            });
        }
        Ok(Rows(places))
    }
}
