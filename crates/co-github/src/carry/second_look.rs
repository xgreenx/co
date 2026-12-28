//! `second-look.toml`: who reads a request again after a push.

use std::{
    collections::BTreeSet,
    slice,
};

use co_core::{
    Build,
    ConfigError,
    Globs,
    PathRule,
    Positions,
    Repo,
    Routing,
    Switches,
};
use serde::Deserialize;

use super::Step;

/// Files and the positions that read a change of them.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadBy {
    /// The files.
    pub files: Globs,
    /// The positions, by the keys of their roles.
    pub roles: Vec<String>,
}

impl ReadBy {
    fn names(&self, role: &str) -> bool {
        self.roles.iter().any(|named| named == role)
    }
}

/// Files and the positions that always read a change of them.
#[derive(Clone, Debug, PartialEq)]
pub struct AlwaysReadBy {
    /// The files, in each repository.
    pub files: Globs,
    /// The path rules of `routing.toml` whose importance the entry names, each with the files of its repository.
    pub paths: Vec<PathRule>,
    /// The positions, by the keys of their roles.
    pub roles: Vec<String>,
}

impl AlwaysReadBy {
    /// Whether `role` always reads `file` of `repo`.
    fn calls(&self, role: &str, repo: &Repo, file: &str) -> bool {
        let ruled = || {
            let mut rules = self.paths.iter();
            rules.any(|rule| rule.matches(repo.as_str(), file))
        };
        self.roles.iter().any(|named| named == role)
            && (self.files.holds(file) || ruled())
    }
}

/// Who reads a request again after a push that changes it.
#[derive(Clone, Debug, PartialEq)]
pub struct SecondLook {
    /// Whether every reviewer does, whatever the files that their approves name.
    pub enforce_reviews: bool,
    /// The files whose change every reviewer reads all the same.
    pub all_read: Globs,
    /// The files that nobody but these positions reads again, unless an approve names one: also a new one, and one of
    /// `all_read`. Of several entries that hold a file each counts.
    pub only_read_by: Vec<ReadBy>,
    /// The files whose change these positions read all the same, whatever `only_read_by` says.
    pub always_read_by: Vec<AlwaysReadBy>,
}

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SecondLookFile {
    enforce_reviews: bool,
    all_read: Globs,
    only_read_by: Vec<ReadBy>,
    always_read_by: Vec<AlwaysRow>,
}

impl Default for SecondLookFile {
    fn default() -> SecondLookFile {
        SecondLookFile {
            enforce_reviews: SecondLook::default().enforce_reviews,
            all_read: Globs::default(),
            only_read_by: Vec::new(),
            always_read_by: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AlwaysRow {
    #[serde(default)]
    files: Globs,
    #[serde(default)]
    importance: Vec<String>,
    roles: Vec<String>,
}

impl AlwaysRow {
    /// The entry with the rules of `routing` that it names. Refused where it names no file and no importance, or an
    /// importance that `routing` does not have.
    fn ruled(self, routing: Option<&Routing>) -> Result<AlwaysReadBy, ConfigError> {
        if self.files.globs.is_empty() && self.importance.is_empty() {
            return Err(ConfigError::Empty {
                place: format!(
                    "{}: an entry of always_read_by without files and importance",
                    SecondLook::FILE
                ),
            });
        }
        let known = routing
            .into_iter()
            .flat_map(|routing| routing.importance.keys());
        ConfigError::unless_known(
            "importance of second-look.toml",
            &self.importance,
            known,
        )?;
        let rules = routing.into_iter().flat_map(|routing| &routing.paths);
        let paths = rules.filter(|rule| self.importance.contains(&rule.importance));
        Ok(AlwaysReadBy {
            paths: paths.cloned().collect(),
            files: self.files,
            roles: self.roles,
        })
    }
}

/// Every reviewer reads it again.
impl Default for SecondLook {
    fn default() -> SecondLook {
        SecondLook {
            enforce_reviews: true,
            all_read: Globs::default(),
            only_read_by: Vec::new(),
            always_read_by: Vec::new(),
        }
    }
}

impl Switches for SecondLook {
    fn switches(&self) -> Positions {
        let SecondLook {
            enforce_reviews,
            only_read_by,
            all_read: _,
            always_read_by: _,
        } = self;
        [
            ("enforce_reviews", *enforce_reviews),
            ("only_read_by", !only_read_by.is_empty()),
        ]
        .map(|(key, is_on)| (key.to_owned(), is_on.into()))
        .into()
    }
}

impl SecondLook {
    /// The file's name.
    pub const FILE: &str = "second-look.toml";

    /// What `build` says; its default without the file. Refused where it names a position whose verdict nobody gives, or
    /// an importance that `routing.toml` does not have.
    pub fn of(build: &Build) -> Result<SecondLook, ConfigError> {
        let file: SecondLookFile =
            build.read_if_there(SecondLook::FILE)?.unwrap_or_default();
        let by_importance = file
            .always_read_by
            .iter()
            .any(|entry| !entry.importance.is_empty());
        let routing = by_importance.then(|| Routing::load(build)).transpose()?;
        let always = file.always_read_by.into_iter();
        let look = SecondLook {
            enforce_reviews: file.enforce_reviews,
            all_read: file.all_read,
            only_read_by: file.only_read_by,
            always_read_by: always
                .map(|entry| entry.ruled(routing.as_ref()))
                .collect::<Result<_, _>>()?,
        };
        let only = look.only_read_by.iter().map(|entry| &entry.roles);
        let always = look.always_read_by.iter().map(|entry| &entry.roles);
        let mut named = only.chain(always).flatten().peekable();
        if named.peek().is_none() {
            return Ok(look);
        }
        let roles = build.roles()?;
        match named.find(|role| !roles.gives(slice::from_ref(*role))) {
            Some(role) => Err(ConfigError::Unseated {
                place: SecondLook::FILE.to_owned(),
                group: vec![role.clone()],
            }),
            None => Ok(look),
        }
    }

    /// `step` of a request in `repo` as the position `role` reads it: with the files that only others read apart.
    pub(crate) fn read_by(&self, role: &str, repo: &Repo, step: Step) -> Step {
        let always = |file: &str| {
            let mut entries = self.always_read_by.iter();
            entries.any(|entry| entry.calls(role, repo, file))
        };
        let others = |file: &String| {
            let holding = || {
                let entries = self.only_read_by.iter();
                entries.filter(|entry| entry.files.holds(file))
            };
            holding().next().is_some()
                && !holding().any(|entry| entry.names(role))
                && !always(file)
        };
        type Files = BTreeSet<String>;
        let (mut apart, changed): (Files, Files) =
            step.changed.into_iter().partition(others);
        let (new_apart, new): (Files, Files) = step.new.into_iter().partition(others);
        apart.extend(new_apart);
        let step = Step {
            changed,
            new,
            all_read: None,
            others: apart,
        };
        let all_read = step
            .files()
            .find(|file| always(file) || self.all_read.holds(file))
            .map(str::to_owned);
        Step { all_read, ..step }
    }
}
