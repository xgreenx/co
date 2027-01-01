//! One rule of the table: what fires it, for whom, and what it says or delivers.

use std::path::{
    Component,
    Path,
    PathBuf,
};

use co_core::Repo;
use co_store::Row;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::cmd::hook::triggers::{
    event::Event,
    trigger::Trigger,
};

/// One rule: what fires it, for whom, and the facts it delivers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// The rule's name, which its fire prints.
    pub name: RuleName,
    /// The roles it is for, as the staff names them; empty for every role.
    #[serde(default)]
    pub roles: Vec<String>,
    /// The tools whose calls fire it, by name; empty for every tool, and for an event that is no call.
    #[serde(default)]
    pub tool: Vec<String>,
    /// What fires it: any one of these.
    pub when: Vec<Trigger>,
    /// The facts it delivers in a replay.
    #[serde(default)]
    pub deliver: Vec<Fact>,
    /// The line it says in a running conversation; a rule without one speaks in a replay alone.
    #[serde(default)]
    pub say: Option<Say>,
}

/// A rule's name, which names its mark's file: small letters, digits and `-`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct RuleName(String);

/// A text that is no rule's name.
#[derive(Debug, Error)]
#[error("{0:?} is no rule name: small letters, digits and `-`")]
pub struct RuleNameError(String);

impl RuleName {
    /// The name as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RuleName {
    type Error = RuleNameError;

    fn try_from(name: String) -> Result<RuleName, RuleNameError> {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        match !name.is_empty() && name.bytes().all(plain) {
            true => Ok(RuleName(name)),
            false => Err(RuleNameError(name)),
        }
    }
}

/// The line a rule says in a running conversation.
#[derive(Debug, Deserialize)]
pub struct Say {
    /// Whether it says it now.
    pub live: bool,
    /// The line.
    pub line: String,
    /// The files whose texts follow the line, in the table one path or a list.
    #[serde(default, rename = "file")]
    pub files: Files,
}

/// The files of a rule, in the order they are read.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "OneOrMore")]
pub struct Files(Vec<UnderHome>);

/// How the table writes them.
#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMore {
    One(String),
    More(Vec<String>),
}

impl TryFrom<OneOrMore> for Files {
    type Error = UnderHomeError;

    fn try_from(written: OneOrMore) -> Result<Files, UnderHomeError> {
        let paths = match written {
            OneOrMore::One(path) => vec![path],
            OneOrMore::More(paths) => paths,
        };
        let files = paths.into_iter().map(UnderHome::try_from);
        files.collect::<Result<_, _>>().map(Files)
    }
}

/// A path under the home folder, written `~/a/b`: the names after `~/`, none of them `..`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct UnderHome(PathBuf);

/// A text that is no path under the home folder.
#[derive(Debug, Error)]
#[error("{0:?} is no path under the home folder: write `~/`, then names without `..`")]
pub struct UnderHomeError(String);

impl TryFrom<String> for UnderHome {
    type Error = UnderHomeError;

    fn try_from(path: String) -> Result<UnderHome, UnderHomeError> {
        let plain = |part: Component<'_>| matches!(part, Component::Normal(_));
        path.strip_prefix("~/")
            .map(Path::new)
            .filter(|names| names.file_name().is_some() && names.components().all(plain))
            .map(|names| UnderHome(names.to_owned()))
            .ok_or(UnderHomeError(path))
    }
}

/// What a live rule says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said<'t> {
    /// The rule's name.
    pub rule: &'t str,
    /// Its line.
    pub line: &'t str,
    /// The files whose texts follow the line, under the home folder.
    pub files: Vec<&'t Path>,
}

impl Rule {
    /// Whether `event` is of the rule's tools and any of its triggers fires on it.
    pub(crate) fn fires_on(&self, event: &Event) -> bool {
        let its_tool = match event {
            Event::Call { call, .. } => {
                self.tool.is_empty() || self.tool.contains(&call.tool.tool_name)
            }
            _ => self.tool.is_empty(),
        };
        its_tool && self.when.iter().any(|trigger| trigger.fires_on(event))
    }

    /// Whether any of its triggers fires as the chat of `row` comes to it, a row of a task in `repos`.
    pub(crate) fn fires_at(&self, row: &Row, repos: &[Repo]) -> bool {
        self.tool.is_empty()
            && self.when.iter().any(|trigger| trigger.fires_at(row, repos))
    }

    /// Whether a member of `role` reads it: one for every role, or one that names it.
    pub(crate) fn is_for(&self, role: Option<&str>) -> bool {
        self.roles.is_empty()
            || role.is_some_and(|role| self.roles.iter().any(|named| named == role))
    }

    /// The files it says, under the home folder.
    pub(crate) fn files(&self) -> impl Iterator<Item = &Path> {
        let files = self.say.iter().flat_map(|say| &say.files.0);
        files.map(|file| file.0.as_path())
    }

    /// What it says, with its line `line`.
    pub(crate) fn said<'t>(&'t self, line: &'t str) -> Said<'t> {
        Said {
            rule: self.name.as_str(),
            line,
            files: self.files().collect(),
        }
    }

    /// The percents of the battery it speaks at.
    pub(crate) fn steps(&self) -> impl Iterator<Item = u8> {
        self.when
            .iter()
            .filter_map(|when| match when {
                Trigger::Battery(steps) => Some(steps),
                _ => None,
            })
            .flatten()
            .copied()
    }

    /// The rule's fire at `event`.
    pub(crate) fn fire(&self, event: &Event) -> Fire {
        let (line, delivered) = match event {
            Event::Call {
                line, delivered, ..
            }
            | Event::Reply {
                line, delivered, ..
            } => (*line, *delivered),
            Event::Message { line, .. } | Event::Prompt { line, .. } => (*line, *line),
        };
        Fire {
            rule: self.name.0.clone(),
            line,
            delivered,
            deliver: self.deliver.clone(),
        }
    }
}

/// A fact a rule delivers, word for word as the memory store holds it, and the decision it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// The fact's text.
    pub fact: String,
    /// The decision the fact comes from, by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Where a rule fired: the transcript line of the call or prompt that fired it, and the line its facts reach the
/// conversation at, the call's result or the prompt itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fire {
    /// The rule's name.
    pub rule: String,
    /// The line of the call or prompt that fired it, counted from 0.
    pub line: usize,
    /// The line its facts reach the conversation at, counted from 0.
    pub delivered: usize,
    /// The facts it delivers.
    pub deliver: Vec<Fact>,
}
