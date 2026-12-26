//! The lints that a change is read by, and `lints.toml`, which says what each of them does.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Build,
    ConfigError,
    Refuses,
};
use serde::Deserialize;
use thiserror::Error;

use crate::{
    change::Edited,
    find::{
        Find,
        Found,
        LintName,
    },
};

/// The settings' name in the build folder.
const LINTS: &str = "lints.toml";
/// The lint for a function that belongs on the type of its first parameter.
pub(crate) const FREE_FUNCTION: &str = "free-function";
/// The lint for a setter that changes what a check read before something was stored under it.
pub(crate) const LOOSENED_CHECK: &str = "loosened-check";
/// The lint for the classic holes of a contract.
pub(crate) const CONTRACT_HOLE: &str = "contract-hole";
/// The lint for a check of a contract that no test misses.
pub(crate) const UNTESTED_GUARD: &str = "untested-guard";

/// A lint: what it is called, what the author of a change is asked at each place it finds, and how it finds them.
#[derive(Debug)]
pub struct Lint {
    /// Its name, in the settings and in an answer.
    pub name: &'static str,
    /// The question, where the settings give no other words.
    pub question: &'static str,
    /// What it does where the settings don't say.
    pub starts: LintMode,
    /// How the names of the files end that it reads.
    pub reads: &'static [&'static str],
    /// How it finds places.
    pub finds: Finds,
}

/// How a lint finds the places that a change adds. What stood before the change is no find.
#[derive(Clone, Copy, Debug)]
pub enum Finds {
    /// In one file at a time, in the process that parses it; else why the file does not read.
    InFile(fn(&Edited<'_>) -> Result<Vec<Find>, String>),
    /// Over the whole change, by whoever holds what it needs beside the files' texts.
    InChange,
}

/// What a lint does with what it finds.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum LintMode {
    /// Nothing.
    Off,
    /// The author of the change is asked, and nothing waits for the answer.
    #[default]
    Told,
    /// An approve waits for the author's answers and for a reviewer's judgement of them.
    Ask,
    /// The author is asked, and the request stays a draft as long as a find is there.
    Refuse,
}

impl Lint {
    /// Every lint.
    pub const ALL: &[Lint] = &[
        Lint {
            name: FREE_FUNCTION,
            question: "Why is this no method of its first parameter's type?",
            starts: LintMode::Refuse,
            reads: &[".rs"],
            finds: Finds::InChange,
        },
        Lint {
            name: LOOSENED_CHECK,
            question: "This setter changes what that check read. Does the check still hold, and where?",
            starts: LintMode::Told,
            reads: &[".sol"],
            finds: Finds::InChange,
        },
        Lint {
            name: CONTRACT_HOLE,
            question: "What keeps somebody from using this against the contract or its users?",
            starts: LintMode::Told,
            reads: &[".sol"],
            finds: Finds::InChange,
        },
        Lint {
            name: UNTESTED_GUARD,
            question: "Without this guard every test passes. Which test do you add, or why can the guard go?",
            starts: LintMode::Told,
            reads: &[".sol"],
            finds: Finds::InChange,
        },
    ];

    /// The lint called `name`; none where there is none, as of a later version.
    fn called(name: &str) -> Option<&'static Lint> {
        Lint::ALL.iter().find(|lint| lint.name == name)
    }

    /// The names of those of `lints` that read one of `files`, joined.
    pub fn over<'f>(
        lints: &[&Lint],
        files: impl Iterator<Item = &'f str> + Clone,
    ) -> Option<String> {
        let reads = |lint: &&&Lint| files.clone().any(|file| lint.reads(file));
        let names: Vec<&str> = lints.iter().filter(reads).map(|lint| lint.name).collect();
        (!names.is_empty()).then(|| names.join(", "))
    }

    /// Whether it needs nothing but the texts of the changed files.
    fn needs_text_alone(&self) -> bool {
        self.name == FREE_FUNCTION || matches!(self.finds, Finds::InFile(_))
    }

    /// Whether it reads the file at `path`.
    pub(crate) fn reads(&self, path: &str) -> bool {
        self.reads.iter().any(|end| path.ends_with(end))
    }

    /// What those of `lints` that read one file at a time find in `file`, and the first word of one that can't read it.
    pub fn in_file<'l>(
        lints: impl Iterator<Item = &'l Lint>,
        file: &Edited<'_>,
    ) -> (Vec<Found>, Option<String>) {
        let mut found = Vec::new();
        let mut unread = None;
        for lint in lints.filter(|lint| lint.reads(file.path)) {
            let Finds::InFile(finds) = lint.finds else {
                continue;
            };
            match finds(file) {
                Ok(finds) => found.extend(finds.into_iter().map(|find| Found {
                    lint: LintName::fixed(lint.name),
                    file: file.path.to_owned(),
                    find,
                })),
                Err(why) => drop(unread.get_or_insert(why)),
            }
        }
        (found, unread)
    }
}

/// `lints.toml`: what each lint does in a company.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// Whether the authors of changes are asked. Where they are not, those lints alone run that refuse from the start.
    #[serde(default = "Settings::asked")]
    asked: bool,
    /// By the lint's name. One that is not named does what it starts with.
    #[serde(default)]
    lint: BTreeMap<LintName, OfLint>,
    /// By the version of solc, the sha256 of each file that may be it, in hex: one for each kind of machine.
    #[serde(default)]
    solc: BTreeMap<String, Vec<String>>,
}

impl Settings {
    fn asked() -> bool {
        true
    }
}

/// What the settings say of one lint.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OfLint {
    /// What it does; none for what it starts with.
    mode: Option<LintMode>,
    /// The words of its question; none for its own.
    question: Option<String>,
}

/// Settings that can't be followed.
#[derive(Debug, Error)]
pub enum LintsError {
    /// The file does not parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// No lint has this name.
    #[error("{LINTS}: there is no lint {0}")]
    NoLint(LintName),
}

impl Refuses for LintsError {}

/// What each lint does, by a company's settings. Without them, or where they ask nobody, those alone run that refuse from
/// the start.
#[derive(Debug)]
pub struct LintRules(Option<Settings>);

impl LintRules {
    /// Those of the build folder.
    pub fn of(build: &Build) -> Result<LintRules, LintsError> {
        let settings = build.read_if_there::<Settings>(LINTS)?;
        let mut named = settings.iter().flat_map(|settings| settings.lint.keys());
        match named.find(|name| Lint::called(name.as_str()).is_none()) {
            Some(name) => Err(LintsError::NoLint(name.clone())),
            None => Ok(LintRules(settings.filter(|settings| settings.asked))),
        }
    }

    /// The sha256 of each file that may be solc `version`; empty where the settings name none.
    pub(crate) fn solc(&self, version: &str) -> &[String] {
        let sums = self
            .0
            .as_ref()
            .and_then(|settings| settings.solc.get(version));
        sums.map_or(&[], Vec::as_slice)
    }

    /// Whether the author of a change is asked about what they find.
    pub fn ask(&self) -> bool {
        self.0.is_some() && self.any(|mode| mode != LintMode::Off)
    }

    /// The lints that are not off and need nothing but the texts of the changed files.
    pub fn by_text(&self) -> BTreeSet<LintName> {
        let on = Lint::ALL.iter().filter(|lint| lint.needs_text_alone());
        on.filter(|lint| self.of_lint(lint) != LintMode::Off)
            .map(|lint| LintName::fixed(lint.name))
            .collect()
    }

    /// Whether a lint that is not off, and needs nothing but texts, reads the file at `path`.
    pub fn read(&self, path: &str) -> bool {
        let mut by_text = Lint::ALL.iter().filter(|lint| lint.needs_text_alone());
        by_text.any(|lint| lint.reads(path) && self.of_lint(lint) != LintMode::Off)
    }

    /// Whether an approve may have to wait for answers.
    pub fn hold(&self) -> bool {
        self.any(|mode| mode == LintMode::Ask)
    }

    fn any(&self, does: impl Fn(LintMode) -> bool) -> bool {
        Lint::ALL.iter().any(|lint| does(self.of_lint(lint)))
    }

    /// The lints that an approve waits for and that are not among those that `looked`.
    pub fn unlooked(&self, looked: &BTreeSet<LintName>) -> Vec<&'static Lint> {
        let asks = |lint: &&Lint| self.of_lint(lint) == LintMode::Ask;
        let asking = Lint::ALL.iter().filter(asks);
        asking.filter(|lint| !looked.contains(lint.name)).collect()
    }

    /// What the lint called `name` does; nothing where this version has none.
    pub fn mode(&self, name: &str) -> LintMode {
        Lint::called(name).map_or(LintMode::Off, |lint| self.of_lint(lint))
    }

    fn of_lint(&self, lint: &Lint) -> LintMode {
        match &self.0 {
            Some(settings) => settings
                .lint
                .get(lint.name)
                .and_then(|of| of.mode)
                .unwrap_or(lint.starts),
            None if lint.starts == LintMode::Refuse => LintMode::Refuse,
            None => LintMode::Off,
        }
    }

    /// The question of the lint called `name`; none where this version has no such lint.
    pub fn question(&self, name: &str) -> Option<&str> {
        let own = Lint::called(name)?.question;
        let settings = self.0.as_ref();
        let worded = settings.and_then(|settings| settings.lint.get(name));
        Some(worded.and_then(|of| of.question.as_deref()).unwrap_or(own))
    }
}
