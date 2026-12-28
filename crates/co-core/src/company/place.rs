//! The repositories that stand on this computer alone, whose reviewed changes co merges itself.

use std::path::PathBuf;

use serde::Deserialize;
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

    /// Whether the checkout at `git` is one of it.
    pub fn holds(&self, git: &GitDir, home: &Home) -> bool {
        GitDir::of(&self.folder(home)).is_some_and(|own| git.same_repository(&own))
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
