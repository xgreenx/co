//! The checks that a repository keeps: each found a fault once, and runs on each later change. What they say of one stands
//! here as plain data; whoever runs them has the facts.

use std::{
    borrow::Borrow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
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
    /// The names in the settings that no file holds, a line each.
    pub no_file: Vec<String>,
    /// The files that are no check, each with why.
    pub no_check: Vec<String>,
}

impl RepoChecks {
    /// Whether the checks read the file at `path`: they stand on what the Rust compiler knows.
    pub fn read_file(path: &str) -> bool {
        Path::new(path)
            .extension()
            .is_some_and(|ending| ending == "rs")
    }

    /// What is said of them beside what they find, a line each: [`RepoChecks::no_check`], then [`RepoChecks::no_file`].
    pub fn told(&self) -> Vec<String> {
        let told = self.no_check.iter().chain(&self.no_file);
        told.cloned().collect()
    }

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
    /// Where the strength of each check stands in the build folder.
    pub const FILE: &'static str = "intents/strength.toml";

    /// Those of the build folder.
    pub fn of(build: &Build) -> Result<KeptRules, KeptError> {
        let mut strengths = build
            .read_if_there::<BTreeMap<Repo, BTreeMap<String, LintMode>>>(KeptRules::FILE)?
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
            let no_file = named.keys().map(|name| RepoChecks::no_file(name));
            let none = RepoChecks {
                no_file: no_file.collect(),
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

    /// Each repository with what it keeps.
    pub fn all(&self) -> impl Iterator<Item = (&Repo, &RepoChecks)> {
        self.0.iter()
    }

    /// Those of `repo`; none where it keeps none.
    pub fn of_repo(&self, repo: &Repo) -> Option<&RepoChecks> {
        self.0.get(repo)
    }
}

impl RepoChecks {
    fn no_file(name: &str) -> String {
        format!(
            "{} names the check {name:?}, and there is no file of it",
            KeptRules::FILE
        )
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
                Err(why) => read.no_check.push(format!("{}: {why}", path.display())),
            }
        }
        let named = strengths.keys();
        read.no_file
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
    /// What [`RepoChecks::told`] gives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<String>,
}

impl LintMode {
    /// Whether a kept check of this strength holds a change back where `gap` is why it did not look: one that refuses also
    /// where the change itself is why.
    pub fn holds_by(self, gap: &Gap) -> bool {
        match gap {
            Gap::NotYet(_) => self >= LintMode::Ask,
            Gap::Author(_) => self == LintMode::Refuse,
            Gap::Base(_) | Gap::Tool(_) => false,
        }
    }
}

impl Kept {
    /// Why the change stays a draft though no question of a check `of` its repository is open: one that refuses did not look
    /// yet, or the change keeps it from running. What can come by itself is told last.
    pub fn stops(&self, of: &RepoChecks) -> Option<Gap> {
        let gaps = self.gaps();
        let refuses = |name: &KeptName| {
            let check = of.check(name.as_str());
            check.is_some_and(|check| check.strength == LintMode::Refuse)
        };
        let holding = gaps.into_iter().filter_map(|(gap, names)| {
            let names = names.into_iter().filter(|name| refuses(name));
            let names: Vec<&str> = names.map(KeptName::as_str).collect();
            let holds = !names.is_empty() && LintMode::Refuse.holds_by(gap);
            holds.then(|| (gap, Kept::told(gap, &names)))
        });
        holding
            .min_by_key(|(gap, _)| matches!(gap, Gap::NotYet(_)))
            .map(|(gap, told)| match gap {
                Gap::NotYet(_) => Gap::NotYet(told),
                _ => Gap::Author(told),
            })
    }

    /// That the checks called `names` did not look, and why.
    fn told(gap: &Gap, names: &[&str]) -> String {
        format!(
            "these checks that the repository keeps did not look: {}: {}",
            names.join(", "),
            gap.why()
        )
    }

    /// The places that the checks `of` its repository ask about for the change alone, by those whose strength `is` it, a line
    /// each; none where there are none.
    pub fn asks(&self, of: &RepoChecks, is: impl Fn(LintMode) -> bool) -> Option<String> {
        let mut lines = String::new();
        for (one, places) in self.looked() {
            let check = of.check(one.name.as_str());
            let Some(check) = check.filter(|check| is(check.strength)) else {
                continue;
            };
            for place in places.iter().filter(|place| place.asked) {
                let says = match place.stands {
                    KeptStands::Open => "can't tell",
                    _ => "says no",
                };
                let why: Vec<&str> = place.why.split_whitespace().collect();
                lines += &format!(
                    "- {}:{}: the kept check `{}` {says}: {} (it found {} once)\n",
                    place.at.file,
                    place.line,
                    check.name,
                    why.join(" "),
                    check.because
                );
            }
        }
        (!lines.is_empty()).then_some(lines)
    }

    /// The checks that did not look, a line for each reason, and what else is said of them; none where there is neither.
    pub fn unread(&self) -> Option<String> {
        let gaps = self.gaps().into_iter().map(|(gap, names)| {
            let names: Vec<&str> = names.into_iter().map(KeptName::as_str).collect();
            Kept::told(gap, &names)
        });
        let lines = gaps.chain(self.told.iter().cloned());
        let lines: String = lines.map(|line| format!("- {line}\n")).collect();
        (!lines.is_empty()).then_some(lines)
    }

    /// The checks that looked, with their places.
    fn looked(&self) -> impl Iterator<Item = (&KeptAnswer, &[KeptPlace])> {
        self.checks.iter().filter_map(|one| match &one.said {
            KeptSaid::Looked(places) => Some((one, places.as_slice())),
            KeptSaid::Not(_) => None,
        })
    }

    /// What a reader posts beside the change, where strangers read it: each place that is asked about and one question, and
    /// that checks did not look. What a check is called, what it says and which fault it found stay out: they tell where a
    /// guard was missing. None where there is nothing.
    pub fn to_post(&self) -> Option<String> {
        let asked = self.looked().flat_map(|(_, places)| places);
        let asked = asked.filter(|place| place.asked);
        let places: BTreeSet<(&str, usize)> = asked
            .map(|place| (place.at.file.as_str(), place.line))
            .collect();
        let mut lines: String = places
            .into_iter()
            .map(|(file, line)| format!("- {file}:{line}: is this right as it stands?\n"))
            .collect();
        let silent = self.checks.len() - self.looked().count();
        if silent > 0 {
            lines += &format!(
                "- {silent} of the repository's own checks did not look at this change\n"
            );
        }
        (!lines.is_empty()).then_some(lines)
    }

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
            told: of.told(),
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
