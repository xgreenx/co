//! The lints that a change is read by, and `lints.toml`, which says what each of them does.

use std::collections::BTreeMap;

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
    free::NotRust,
};

/// The settings' name in the build folder.
const LINTS: &str = "lints.toml";
/// The lint for a function that belongs on the type of its first parameter.
pub(crate) const FREE_FUNCTION: &str = "free-function";

/// A lint: what it is called, what the author of a change is asked at each place it finds, and how it finds them.
#[derive(Debug)]
pub struct Lint {
    /// Its name, in the settings and in an answer.
    pub name: &'static str,
    /// The question, where the settings give no other words.
    pub question: &'static str,
    /// What it does where the settings don't say.
    pub starts: LintMode,
    /// How it finds places.
    pub finds: Finds,
}

/// How a lint finds the places that a change adds. What stood before the change is no find.
#[derive(Clone, Copy, Debug)]
pub enum Finds {
    /// In one file at a time, in the process that parses it.
    InFile(fn(&Edited<'_>) -> Result<Vec<Find>, NotRust>),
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

/// Every lint.
const ALL: &[Lint] = &[Lint {
    name: FREE_FUNCTION,
    question: "Why is this no method of its first parameter's type?",
    starts: LintMode::Refuse,
    finds: Finds::InChange,
}];

impl Lint {
    /// The lint called `name`; none where there is none, as of a later version.
    fn called(name: &LintName) -> Option<&'static Lint> {
        ALL.iter().find(|lint| lint.name == name.as_str())
    }

    /// What the lints that read one file at a time find in `file`.
    pub(crate) fn in_file(file: &Edited<'_>) -> Result<Vec<Found>, NotRust> {
        let mut found = Vec::new();
        for lint in ALL {
            let Finds::InFile(finds) = lint.finds else {
                continue;
            };
            found.extend(finds(file)?.into_iter().map(|find| Found {
                lint: LintName::fixed(lint.name),
                file: file.path.to_owned(),
                find,
            }));
        }
        Ok(found)
    }
}

/// `lints.toml`: what each lint does in a company.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// By the lint's name. One that is not named does what it starts with.
    #[serde(default)]
    lint: BTreeMap<LintName, OfLint>,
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

/// What each lint does, by a company's settings. Without them those alone run that refuse, and nobody is asked.
#[derive(Debug)]
pub struct LintRules(Option<Settings>);

impl LintRules {
    /// Those of the build folder.
    pub fn of(build: &Build) -> Result<LintRules, LintsError> {
        let settings = build.read_if_there::<Settings>(LINTS)?;
        let mut named = settings.iter().flat_map(|settings| settings.lint.keys());
        match named.find(|name| Lint::called(name).is_none()) {
            Some(name) => Err(LintsError::NoLint(name.clone())),
            None => Ok(LintRules(settings)),
        }
    }

    /// Whether the author of a change is asked about what they find.
    pub fn ask(&self) -> bool {
        self.0.is_some() && self.any(|mode| mode != LintMode::Off)
    }

    /// Whether an approve may have to wait for answers.
    pub fn hold(&self) -> bool {
        self.any(|mode| mode == LintMode::Ask)
    }

    fn any(&self, does: impl Fn(LintMode) -> bool) -> bool {
        ALL.iter().any(|lint| does(self.of_lint(lint)))
    }

    /// What the lint called `name` does; nothing where this version has none.
    pub fn mode(&self, name: &LintName) -> LintMode {
        Lint::called(name).map_or(LintMode::Off, |lint| self.of_lint(lint))
    }

    fn of_lint(&self, lint: &Lint) -> LintMode {
        match &self.0 {
            Some(settings) => settings
                .lint
                .get(&LintName::fixed(lint.name))
                .and_then(|of| of.mode)
                .unwrap_or(lint.starts),
            None if lint.starts == LintMode::Refuse => LintMode::Refuse,
            None => LintMode::Off,
        }
    }

    /// The question of the lint called `name`; none where this version has no such lint.
    pub fn question(&self, name: &LintName) -> Option<&str> {
        let own = Lint::called(name)?.question;
        let settings = self.0.as_ref();
        let worded = settings.and_then(|settings| settings.lint.get(name));
        Some(worded.and_then(|of| of.question.as_deref()).unwrap_or(own))
    }
}
