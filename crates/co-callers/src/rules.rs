//! Where a person or a program comes into the code of a repository, as its settings tell it.

use crate::{
    Kind,
    lints::{
        Module,
        Package,
        TypeRow,
    },
};
use serde::Deserialize;

/// The entry points of a repository.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Rules {
    /// Each way to tell one. Of two that fit a command, the longer one holds.
    pub(crate) entry: Vec<Rule>,
    /// Its own words on which packages ask a network, a database or a program.
    pub(crate) package: Vec<Package>,
    /// The same of the packages of npm.
    pub(crate) module: Vec<Module>,
    /// Its own words on types whose form does not tell whether they hold a value alone.
    #[serde(rename = "type")]
    pub(crate) types: Vec<TypeRow>,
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
            types: Vec::new(),
        }
    }
}

/// One way to tell an entry point.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Rule {
    /// What it tells.
    pub(crate) kind: Kind,
    /// How.
    #[serde(flatten)]
    pub(crate) by: By,
}

/// What marks an entry point.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum By {
    /// A command that clap reads and that begins with these words; none of them for every command.
    Command(String),
    /// A type that implements this trait.
    Trait(String),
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

    /// The traits whose types are entry points, with what they are.
    pub(crate) fn traits(&self) -> impl Iterator<Item = (&str, Kind)> {
        self.entry.iter().filter_map(|rule| match &rule.by {
            By::Trait(name) => Some((name.as_str(), rule.kind)),
            _ => None,
        })
    }

    /// What a type with the trait `name` is.
    pub(crate) fn implements(&self, name: &str) -> Option<Kind> {
        self.traits()
            .find_map(|(wanted, kind)| (wanted == name).then_some(kind))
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
