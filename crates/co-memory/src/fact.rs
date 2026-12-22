//! A fact of the memory graph, by its id.

use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::scope::FactScope;

static SKILL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9:_-]*$").expect("a valid pattern"));

/// A fact's id in the graph, `F148`: every store answers with the graph's own numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FactId(pub u32);

/// A fact id that does not parse.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a fact id, F<number>: {0:?}")]
pub struct FactIdError(String);

impl FromStr for FactId {
    type Err = FactIdError;

    /// `F148` or `148`, around blanks, as a picker writes an id it was shown.
    fn from_str(text: &str) -> Result<FactId, FactIdError> {
        let digits = text.trim().trim_start_matches('F');
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(FactIdError(text.to_owned()));
        }
        digits.parse().map(FactId).map_err(|_| FactIdError(text.to_owned()))
    }
}

impl fmt::Display for FactId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "F{}", self.0)
    }
}

/// What a fact is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FactKind {
    /// A rule in force.
    Rule,
    /// A decision, with its reason.
    Decision,
    /// A quirk of a model, a tool or a service.
    Quirk,
    /// A lesson a task left.
    Lesson,
    /// A bug and its fix.
    Bug,
    /// An open or settled issue.
    Issue,
    /// A skill: what it is for, loaded with `co skill <name>`.
    Skill,
    /// A tool or connector whose tools arrive deferred, loaded through ToolSearch.
    Tool,
}

/// How a session loads what a skill or tool fact names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Load {
    /// `co skill <name>`.
    Skill(SkillName),
    /// ToolSearch with this query, such as `select:<tool>,<tool>`.
    Tool(ToolQuery),
}

/// A skill's name, as `co skill` takes it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SkillName(String);

/// A ToolSearch query that loads a tool or a connector's tools.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ToolQuery(String);

/// A skill name or tool query that does not parse.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    /// Not a skill's name.
    #[error("not a skill name: {0:?}")]
    Skill(String),
    /// An empty or multi-line ToolSearch query.
    #[error("not a ToolSearch query: {0:?}")]
    Tool(String),
}

impl FromStr for SkillName {
    type Err = LoadError;

    fn from_str(text: &str) -> Result<SkillName, LoadError> {
        if SKILL.is_match(text) {
            Ok(SkillName(text.to_owned()))
        } else {
            Err(LoadError::Skill(text.to_owned()))
        }
    }
}

impl TryFrom<String> for SkillName {
    type Error = LoadError;

    fn try_from(text: String) -> Result<SkillName, LoadError> {
        text.parse()
    }
}

impl From<SkillName> for String {
    fn from(name: SkillName) -> String {
        name.0
    }
}

impl FromStr for ToolQuery {
    type Err = LoadError;

    fn from_str(text: &str) -> Result<ToolQuery, LoadError> {
        if text.trim().is_empty() || text.contains('\n') {
            Err(LoadError::Tool(text.to_owned()))
        } else {
            Ok(ToolQuery(text.to_owned()))
        }
    }
}

impl TryFrom<String> for ToolQuery {
    type Error = LoadError;

    fn try_from(text: String) -> Result<ToolQuery, LoadError> {
        text.parse()
    }
}

impl From<ToolQuery> for String {
    fn from(query: ToolQuery) -> String {
        query.0
    }
}

/// Where a fact comes from: a `path:line` and that line's text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cite {
    /// `path:line`.
    pub source: String,
    /// The cited line's text, which the held filter looks for in the conversation.
    #[serde(default)]
    pub line: Option<String>,
}

/// A fact of the graph, as its JSONL export writes it; fields the hook does not read are left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// Its id.
    pub id: FactId,
    /// What it is.
    pub kind: FactKind,
    /// The fact.
    pub text: String,
    /// Its reason, when it has one.
    #[serde(default)]
    pub because: Option<String>,
    /// The day it was recorded.
    #[serde(default)]
    pub at: Option<String>,
    /// The decision it records, `P-…` or `D-…`.
    #[serde(default)]
    pub decision: Option<String>,
    /// Where it comes from.
    #[serde(default)]
    pub cites: Vec<Cite>,
    /// How a session loads the skill or tool it names.
    #[serde(default)]
    pub load: Option<Load>,
    /// The roles it is kept for.
    #[serde(default, skip_serializing_if = "FactScope::is_everyone")]
    pub scope: FactScope,
}

/// The graph's facts by id.
pub trait Facts {
    /// The fact with this id, if the graph holds it.
    fn fact(&self, id: FactId) -> Option<&Fact>;

    /// Every fact the graph holds.
    fn all(&self) -> Vec<&Fact>;
}
