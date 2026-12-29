//! Where a person or a program comes into the code of a repository, as its settings tell it.

use crate::{
    Kind,
    lints::{
        Module,
        Package,
        TypeRow,
        rows,
    },
};
use co_core::Globs;
use co_facts::Condition;
use serde::Deserialize;
use std::collections::BTreeSet;

/// The entry points of a repository.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Rules {
    /// Each way to tell one. Of two that fit a command, the longer one holds.
    pub(crate) entry: Vec<Rule>,
    /// Its own words on which packages ask a network, a database or a program.
    #[serde(deserialize_with = "rows")]
    pub(crate) package: Vec<Package>,
    /// The same of the packages of npm.
    #[serde(deserialize_with = "rows")]
    pub(crate) module: Vec<Module>,
    /// Its own words on types whose form does not tell whether they hold a value alone.
    #[serde(rename = "type")]
    pub(crate) types: Vec<TypeRow>,
    /// What of it serves tests alone.
    pub(crate) tests: ForTests,
}

/// What of a project serves tests alone, beside what cargo and the usual names tell.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ForTests {
    /// Patterns of paths: files that no compiler tells of, such as scripts.
    pub(crate) files: Globs,
    /// The features of cargo that only tests switch on; without it those of a usual name.
    features: Option<BTreeSet<String>>,
}

/// The usual names of features that only tests switch on.
const FEATURES: [&str; 10] = [
    "fixtures",
    "test",
    "test-fixtures",
    "test-helpers",
    "test-support",
    "test-util",
    "test-utils",
    "testing",
    "testkit",
    "testutils",
];

impl ForTests {
    /// Whether what stands under the condition `needs` is there for tests alone.
    pub(crate) fn hold(&self, needs: &Condition) -> bool {
        match needs {
            Condition::All(parts) => parts.iter().any(|part| self.hold(part)),
            Condition::Any(parts) => parts.iter().all(|part| self.hold(part)),
            Condition::Test => true,
            Condition::Feature(name) => match &self.features {
                Some(own) => own.contains(name),
                None => FEATURES.contains(&name.replace('_', "-").as_str()),
            },
            Condition::Other => false,
        }
    }
}

impl Default for Rules {
    /// Every command that clap reads.
    fn default() -> Rules {
        Rules {
            entry: vec![Rule {
                kind: Kind::Command,
                by: By::Command(String::new()),
            }],
            package: Vec::new(),
            module: Vec::new(),
            tests: ForTests::default(),
            types: Vec::new(),
        }
    }
}

/// One way to tell an entry point.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "WrittenRule")]
pub(crate) struct Rule {
    /// What it tells.
    pub(crate) kind: Kind,
    /// How.
    pub(crate) by: By,
}

/// An entry point's row as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenRule {
    kind: Kind,
    command: Option<String>,
    #[serde(rename = "trait")]
    of_trait: Option<String>,
    calls: Option<String>,
    name: Option<String>,
}

/// Why such a row tells no entry point.
#[derive(Debug, thiserror::Error)]
#[error(
    "an `[[entry]]` has one of `command`, `trait` and `calls`, and beside a `trait` it may have a `name`"
)]
pub(crate) struct NoRule;

impl TryFrom<WrittenRule> for Rule {
    type Error = NoRule;

    fn try_from(row: WrittenRule) -> Result<Rule, NoRule> {
        let by = match (row.command, row.of_trait, row.calls, row.name) {
            (Some(words), None, None, None) => By::Command(words),
            (None, Some(of), None, name) => By::Trait { of, name },
            (None, None, Some(called), None) => By::Calls(called),
            _ => return Err(NoRule),
        };
        Ok(Rule { kind: row.kind, by })
    }
}

/// What marks an entry point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// A command that clap reads and that begins with these words; none of them for every command.
    Command(String),
    /// A type that implements this trait.
    Trait {
        /// The trait.
        of: String,
        /// The type's constant that holds what the entry point is called; without it that is the type's own name.
        name: Option<String>,
    },
    /// A function that calls this one, written `<package>::<name>`.
    Calls(String),
}

impl Rules {
    /// What the command of `words` is.
    pub(crate) fn command(&self, words: &str) -> Option<Kind> {
        let fits = |begin: &str| {
            words.strip_prefix(begin).is_some_and(|rest| {
                begin.is_empty() || rest.is_empty() || rest.starts_with(' ')
            })
        };
        let rules = self.entry.iter().filter_map(|rule| match &rule.by {
            By::Command(begin) if fits(begin) => Some((begin.len(), rule.kind)),
            _ => None,
        });
        rules
            .max_by_key(|(length, _)| *length)
            .map(|(_, kind)| kind)
    }

    /// The constants that name entry points.
    pub(crate) fn names(&self) -> BTreeSet<&str> {
        let names = self.entry.iter().filter_map(|rule| match &rule.by {
            By::Trait { name, .. } => name.as_deref(),
            _ => None,
        });
        names.collect()
    }

    /// What a type with the trait `name` is, and the constant that names it.
    pub(crate) fn implements(&self, name: &str) -> Option<(Kind, Option<&str>)> {
        self.entry.iter().find_map(|rule| match &rule.by {
            By::Trait { of, name: named } if of == name => {
                Some((rule.kind, named.as_deref()))
            }
            _ => None,
        })
    }

    /// What a function is that calls `name` of `package`.
    pub(crate) fn calls(&self, package: &str, name: &str) -> Option<Kind> {
        self.entry.iter().find_map(|rule| match &rule.by {
            By::Calls(wanted) if wanted.split_once("::") == Some((package, name)) => {
                Some(rule.kind)
            }
            _ => None,
        })
    }
}
