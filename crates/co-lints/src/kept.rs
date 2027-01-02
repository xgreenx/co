//! The checks that a repository keeps: each found a fault once, and runs on each later change. What they say of one stands
//! here as plain data; whoever runs them has the facts.

use std::{
    borrow::Borrow,
    collections::BTreeMap,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    ConfigError,
    IfThere as _,
    Refuses,
    Repo,
    attached::Sum,
    checked_text,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    find::{
        Gap,
        Origin,
    },
    lints::{
        Lint,
        LintMode,
    },
};

/// The folder of the kept checks below the build folder: `<owner>/<name>/<check>.txt`.
const FOLDER: &str = "intents";
/// How strong each check is, by its repository and its name.
const STRENGTHS: &str = "intents/strength.toml";
/// The names that the checks of one repository have for some steps, beside them.
const GROUPS: &str = "groups.txt";
/// How a check's file ends.
const ENDING: &str = ".txt";

/// A kept check's name: `write-behind-check`.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct KeptName(String);

checked_text!(
    KeptName,
    |text| text
        .split('-')
        .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase())),
    String,
    |text| format!("a kept check's name is lower-case words joined by `-`: {text:?}")
);

impl KeptName {
    /// Its text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for KeptName {
    fn borrow(&self) -> &str {
        &self.0
    }
}

/// One kept check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptCheck {
    /// Its name.
    pub name: KeptName,
    /// The link of the fault that it found.
    pub because: String,
    /// The place where it said no then: a commit, a file and a line.
    pub said_no_at: String,
    /// The check, with an empty line for each of the two above it, so that its lines keep their numbers.
    pub text: String,
    /// What it does with what it finds.
    pub strength: LintMode,
}

/// Why a file below [`FOLDER`] is no kept check.
#[derive(Debug, Error)]
enum NotKept {
    #[error("{0}")]
    Name(String),
    #[error("a lint has its name")]
    OfLint,
    #[error("its first line is `because <the link of the fault that it found>`")]
    NoFault,
    #[error("its second line is `said no at <commit> <file>:<line>`")]
    NoPlace,
    #[error("it is not read: {0}")]
    File(#[from] io::Error),
}

impl KeptCheck {
    fn read(name: &str, path: &Path, strength: LintMode) -> Result<KeptCheck, NotKept> {
        let name: KeptName = name.parse().map_err(NotKept::Name)?;
        if Lint::called(name.as_str()).is_some() {
            return Err(NotKept::OfLint);
        }
        let text = fs::read_to_string(path)?;
        let mut lines = text.lines();
        let mut behind = |words: &str| {
            let said = lines.next()?.strip_prefix(words)?.trim();
            (!said.is_empty()).then(|| said.to_owned())
        };
        let because = behind("because ").ok_or(NotKept::NoFault)?;
        let said_no_at = behind("said no at ").ok_or(NotKept::NoPlace)?;
        let check: Vec<&str> = lines.collect();
        Ok(KeptCheck {
            name,
            because,
            said_no_at,
            text: format!("\n\n{}\n", check.join("\n").trim_end()),
            strength,
        })
    }

    /// The digest of its text: another one is another check, though its name is the same.
    pub fn sum(&self) -> Sum {
        Sum::of(&self.text)
    }
}

/// The kept checks of one repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoChecks {
    /// Those that are not off: what refuses first, then what asks.
    pub checks: Vec<KeptCheck>,
    /// The names that they have for some steps; empty where there are none.
    pub groups: String,
    /// What the settings name and no file holds, and each file that is no check, a line each.
    pub told: Vec<String>,
}

impl RepoChecks {
    /// The check called `name`.
    pub fn check(&self, name: &str) -> Option<&KeptCheck> {
        self.checks.iter().find(|check| check.name.as_str() == name)
    }
}

/// Kept checks that can't be read.
#[derive(Debug, Error)]
pub enum KeptError {
    /// Their strengths do not parse, or the groups of one repository are not read.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A folder of them is not read.
    #[error("{folder}: {source}")]
    Folder {
        /// The folder.
        folder: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl Refuses for KeptError {}

/// The kept checks of each repository, by a company's build folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptRules(BTreeMap<Repo, RepoChecks>);

impl KeptRules {
    /// Those of the build folder.
    pub fn of(build: &Build) -> Result<KeptRules, KeptError> {
        let mut strengths = build
            .read_if_there::<BTreeMap<Repo, BTreeMap<String, LintMode>>>(STRENGTHS)?
            .unwrap_or_default();
        let folder = build.path().join(FOLDER);
        let mut all = BTreeMap::new();
        for (owner, at) in folder.entries()? {
            for (name, at) in at.entries()? {
                let Ok(repo) = format!("{owner}/{name}").parse::<Repo>() else {
                    continue;
                };
                let strengths = strengths.remove(&repo).unwrap_or_default();
                let checks = RepoChecks::read(&at, strengths)?;
                if checks != RepoChecks::default() {
                    all.insert(repo, checks);
                }
            }
        }
        for (repo, named) in strengths {
            let told = named.keys().map(|name| RepoChecks::no_file(name)).collect();
            let none = RepoChecks {
                told,
                ..RepoChecks::default()
            };
            all.insert(repo, none);
        }
        Ok(KeptRules(all))
    }

    /// The repositories with a check that is not off: their facts are always made.
    pub fn repos(&self) -> impl Iterator<Item = &Repo> {
        let kept = self.0.iter().filter(|(_, of)| !of.checks.is_empty());
        kept.map(|(repo, _)| repo)
    }

    /// Those of `repo`; none where it keeps none.
    pub fn of_repo(&self, repo: &Repo) -> Option<&RepoChecks> {
        self.0.get(repo)
    }
}

impl RepoChecks {
    fn no_file(name: &str) -> String {
        format!("{STRENGTHS} names the check {name:?}, and there is no file of it")
    }

    fn read(
        folder: &Path,
        mut strengths: BTreeMap<String, LintMode>,
    ) -> Result<RepoChecks, KeptError> {
        let mut read = RepoChecks::default();
        for (file, path) in folder.entries()? {
            if file == GROUPS {
                let groups = fs::read_to_string(&path);
                read.groups = groups.map_err(|source| KeptError::Folder {
                    folder: path,
                    source,
                })?;
                continue;
            }
            let Some(name) = file.strip_suffix(ENDING) else {
                continue;
            };
            let strength = strengths.remove(name).unwrap_or_default();
            if strength == LintMode::Off {
                continue;
            }
            match KeptCheck::read(name, &path, strength) {
                Ok(check) => read.checks.push(check),
                Err(why) => read.told.push(format!("{}: {why}", path.display())),
            }
        }
        let named = strengths.keys();
        read.told
            .extend(named.map(|name| RepoChecks::no_file(name)));
        read.checks.sort_by(|one, other| {
            other
                .strength
                .cmp(&one.strength)
                .then_with(|| one.name.cmp(&other.name))
        });
        if read.checks.is_empty() {
            // Nothing asks by them.
            read.groups.clear();
        }
        Ok(read)
    }
}

trait Entries {
    /// What lies in the folder, by its name; nothing where there is no such folder.
    fn entries(&self) -> Result<BTreeMap<String, PathBuf>, KeptError>;
}

impl Entries for Path {
    fn entries(&self) -> Result<BTreeMap<String, PathBuf>, KeptError> {
        let failed = |source| KeptError::Folder {
            folder: self.to_owned(),
            source,
        };
        if self.is_file() {
            return Ok(BTreeMap::new());
        }
        let Some(read) = fs::read_dir(self).if_there().map_err(failed)? else {
            return Ok(BTreeMap::new());
        };
        let mut all = BTreeMap::new();
        for entry in read {
            let entry = entry.map_err(failed)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            all.insert(name, entry.path());
        }
        Ok(all)
    }
}

/// What a place is known by at a later head, where its line may have moved.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlaceIn {
    /// Its file.
    pub file: String,
    /// The function that it stands in.
    pub function: String,
    /// The text of its line, without the white space around it.
    pub text: String,
    /// Which of the function's lines with that text it is, from 1.
    pub nth: usize,
}

/// How a place stands by a kept check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeptStands {
    /// It says yes there, or is not about it.
    Fine,
    /// It can't tell.
    Open,
    /// It says no.
    No,
}

/// A place that a kept check tells of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptPlace {
    /// Which one.
    #[serde(flatten)]
    pub at: PlaceIn,
    /// Its line in the file after the change, from 1, for a reader to go to.
    pub line: usize,
    /// How it stands.
    pub stands: KeptStands,
    /// Whether the change alone is a reason to ask its author about it.
    pub asked: bool,
    /// What the check says of it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// What one kept check says of a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeptSaid {
    /// It looked. Here is each place that it says no to or can't tell of and that differs from the commit before, with those
    /// that are fine in the same functions.
    Looked(Vec<KeptPlace>),
    /// It didn't look, which is no word that nothing is wrong.
    Not(Gap),
}

/// A kept check with what it says of a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptAnswer {
    /// The check.
    pub name: KeptName,
    /// [`KeptCheck::sum`].
    pub sum: Sum,
    /// What it says.
    pub said: KeptSaid,
}

/// What the kept checks of its repository say of a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// Whose the change is: none of somebody else's gets facts.
    pub origin: Origin,
    /// Each check.
    pub checks: Vec<KeptAnswer>,
    /// [`RepoChecks::told`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<String>,
}

impl Kept {
    /// The answer where none of `of` looked at a change of `origin`, for one reason.
    pub fn none_of(of: &RepoChecks, origin: Origin, gap: &Gap) -> Kept {
        let checks = of.checks.iter().map(|check| KeptAnswer {
            name: check.name.clone(),
            sum: check.sum(),
            said: KeptSaid::Not(gap.clone()),
        });
        Kept {
            origin,
            checks: checks.collect(),
            told: of.told.clone(),
        }
    }

    /// The checks that did not look, by why.
    pub fn gaps(&self) -> BTreeMap<&Gap, Vec<&KeptName>> {
        let mut gaps: BTreeMap<&Gap, Vec<&KeptName>> = BTreeMap::new();
        for check in &self.checks {
            if let KeptSaid::Not(gap) = &check.said {
                gaps.entry(gap).or_default().push(&check.name);
            }
        }
        gaps
    }
}
