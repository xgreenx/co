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
use co_facts::{
    Condition,
    Taker,
};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    sync::LazyLock,
};

/// The functions of public packages that take an entry point.
#[expect(
    clippy::expect_used,
    reason = "each test of an entry point reads the file, which no user can change"
)]
static PUBLIC: LazyLock<Takes> = LazyLock::new(|| {
    toml::from_str(include_str!("takes.toml")).expect("the file of this folder reads")
});

/// The rows of the file beside this one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Takes {
    entry: Vec<Rule>,
}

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
            entry: vec![Rule::usual()],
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

impl Rule {
    /// Every command that clap reads.
    fn usual() -> Rule {
        Rule {
            kind: Kind::Command,
            by: By::Command(String::new()),
        }
    }

    /// What it says a function is that is handed to `name` of `package`.
    fn takes(&self, package: &str, name: &str) -> Option<Kind> {
        let By::Takes(handed) = &self.by else {
            return None;
        };
        let is_it = |to: &HandedTo| to.name == name && to.is_of(package);
        handed.iter().any(is_it).then_some(self.kind)
    }
}

/// A function that an entry point is handed to, written `<package>::<function>`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct HandedTo {
    package: String,
    name: String,
}

impl HandedTo {
    /// Whether `package` is its own: code writes `_` for the `-` in a package's name.
    fn is_of(&self, package: &str) -> bool {
        let same = |name: &str| name.replace('-', "_");
        self.package == package || same(&self.package) == same(package)
    }
}

/// Why a text names no such function.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NoTaker {
    /// It has another form.
    #[error(
        "`{0}` in `takes` is no `<package>::<function>`, without the modules between them"
    )]
    Form(String),
    /// Nothing tells of it.
    #[error(
        "`{0}` in `takes`: of {language} nothing is told but {threads}",
        language = Taker::LANGUAGE.map(|package| format!("`{package}`")).join(", "),
        threads = Taker::OF_THREADS.map(|name| format!("`std::{name}`")).join(" and ")
    )]
    Language(String),
}

impl TryFrom<String> for HandedTo {
    type Error = NoTaker;

    fn try_from(written: String) -> Result<HandedTo, NoTaker> {
        let parts: Vec<&str> = written.split("::").collect();
        let &[package, name] = parts.as_slice() else {
            return Err(NoTaker::Form(written));
        };
        if package.is_empty() || name.is_empty() {
            return Err(NoTaker::Form(written));
        }
        let is_thread_s = package == "std" && Taker::OF_THREADS.contains(&name);
        if Taker::LANGUAGE.contains(&package) && !is_thread_s {
            return Err(NoTaker::Language(written));
        }
        Ok(HandedTo {
            package: package.to_owned(),
            name: name.to_owned(),
        })
    }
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
    takes: Option<Vec<HandedTo>>,
    name: Option<String>,
}

/// Why such a row tells no entry point.
#[derive(Debug, thiserror::Error)]
#[error(
    "an `[[entry]]` has one of `command`, `trait`, `calls` and `takes`, and beside a `trait` it may have a `name`"
)]
pub(crate) struct NoRule;

impl TryFrom<WrittenRule> for Rule {
    type Error = NoRule;

    fn try_from(row: WrittenRule) -> Result<Rule, NoRule> {
        let by = match (row.command, row.of_trait, row.calls, row.takes, row.name) {
            (Some(words), None, None, None, None) => By::Command(words),
            (None, Some(of), None, None, name) => By::Trait { of, name },
            (None, None, Some(called), None, None) => By::Calls(called),
            (None, None, None, Some(handed), None) => By::Takes(handed),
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
    /// A function that is handed to one of these.
    Takes(Vec<HandedTo>),
}

impl Rules {
    /// They, with every command that clap reads where they say nothing but `takes`, which tells of no command.
    pub(crate) fn with_usual(mut self) -> Rules {
        let mut rules = self.entry.iter();
        if !self.entry.is_empty() && rules.all(|rule| matches!(rule.by, By::Takes(_))) {
            self.entry.push(Rule::usual());
        }
        self
    }

    /// What a function is that is handed to `name` of `package`: by the repository's own word, else by the public one.
    pub(crate) fn takes(&self, package: &str, name: &str) -> Option<Kind> {
        let mut rules = self.entry.iter().chain(&PUBLIC.entry);
        rules.find_map(|rule| rule.takes(package, name))
    }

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
