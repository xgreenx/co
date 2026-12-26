//! `scopes.toml`: what a change touches, such as SQL, a lock or a public item, told by its changed lines.

use std::{
    collections::HashSet,
    fmt,
    ops::Range,
};

use co_core::{
    Build,
    ConfigError,
    Routing,
    checked_text,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    lines::{
        AnyOf,
        Line,
        Regexp,
    },
    outside::{
        CallId,
        ChangedFile,
    },
};

/// The settings' name in the build folder.
const SCOPES: &str = "scopes.toml";

/// Something of a file at the base and at the head of a change.
struct Sides<T> {
    base: T,
    head: T,
}

/// Items of a file, each as its lines from 0.
type Items = Vec<Range<usize>>;

impl<'t> Sides<Vec<&'t str>> {
    /// The lines of the file whose text at the head is `text`, by its changed `lines`.
    fn of(text: &'t str, lines: impl Iterator<Item = &'t Line<'t>>) -> Self {
        let head: Vec<&str> = text.lines().collect();
        let base = Line::base(&head, lines);
        Sides { base, head }
    }

    /// The items that `marks` open.
    fn items(&self, marks: &AnyOf) -> Sides<Items> {
        Sides {
            base: marks.items(&self.base),
            head: marks.items(&self.head),
        }
    }
}

impl Sides<Items> {
    /// Whether `line` stands in one of them, on its own side.
    fn hold(&self, line: &Line<'_>) -> bool {
        let items = if line.added { &self.head } else { &self.base };
        items
            .iter()
            .any(|item| item.contains(&line.at.saturating_sub(1)))
    }
}

/// What a change touches, as the settings name it: `stored-shape`.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct ScopeName(String);

checked_text!(
    ScopeName,
    |text| {
        text.split('-')
            .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase()))
    },
    String,
    |text| format!("a scope is lower-case words joined by `-`: {text:?}")
);

/// `scopes.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scopes {
    /// The files that a scope reads only if it names its own exceptions, by their path.
    #[serde(default)]
    skip: AnyOf,
    /// A line that is a comment.
    comment: Regexp,
    /// The line above an item that only tests hold.
    #[serde(default)]
    tests: AnyOf,
    /// Each scope; several of one name are one scope.
    #[serde(default)]
    scope: Vec<Scope>,
}

/// A scope, by the changed lines that tell it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    /// Its name.
    name: ScopeName,
    /// Its files, by their path.
    files: AnyOf,
    /// Those of them it doesn't read, in place of the settings' own.
    skip: Option<AnyOf>,
    /// The line that opens an item it reads; the whole file where it names none.
    within: Option<AnyOf>,
    /// An added line that tells it.
    #[serde(default)]
    added: Telling,
    /// A removed line that tells it.
    #[serde(default)]
    removed: Telling,
    /// A line that doesn't, though one of those matches it.
    #[serde(default)]
    unless: AnyOf,
    /// How many such lines a change must hold at least.
    #[serde(default)]
    lines: usize,
}

/// Regular expressions of which one match is enough. One with a group `name` tells only what the other side of the
/// change doesn't name too.
#[derive(Debug, Default, Deserialize)]
#[serde(try_from = "Vec<String>")]
struct Telling(Vec<Regex>);

impl TryFrom<Vec<String>> for Telling {
    type Error = regex::Error;

    fn try_from(texts: Vec<String>) -> Result<Telling, regex::Error> {
        texts
            .iter()
            .map(|text| Regex::new(text))
            .collect::<Result<_, _>>()
            .map(Telling)
    }
}

impl Telling {
    /// The first match in `line`: the name its group holds, if it has one.
    fn name_in<'l>(&self, line: &'l str) -> Option<Option<&'l str>> {
        let captures = self.0.iter().find_map(|pattern| pattern.captures(line))?;
        Some(captures.name("name").map(|name| name.as_str()))
    }

    /// The lines of `mine` that one matches, but for those whose name a line of `others` has too.
    fn told_by<'a, 'l>(
        &'a self,
        mine: &'a [Line<'l>],
        others: &[Line<'l>],
    ) -> impl Iterator<Item = &'a Line<'l>> {
        let kept: HashSet<&str> = others
            .iter()
            .filter_map(|line| self.name_in(line.text)?)
            .collect();
        mine.iter().filter(move |line| {
            let named = self.name_in(line.text);
            named.is_some_and(|name| !name.is_some_and(|name| kept.contains(name)))
        })
    }
}

/// A line that puts a change in a scope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Touched {
    /// The scope.
    pub scope: ScopeName,
    /// What the line is known by; a removed one is counted among its file's removed lines.
    pub id: CallId,
    /// The line's number at the head, from 1; none for a removed line.
    pub line: Option<usize>,
}

/// A scope that a change is in, with the first line that puts it there.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct InScope {
    /// The scope.
    pub scope: ScopeName,
    /// The first line's file.
    pub file: String,
    /// Its number at the head; none for a removed line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// How many lines put it there.
    pub lines: usize,
}

impl InScope {
    /// Each scope of `touched` once, in its order.
    pub(crate) fn of(touched: &[Touched]) -> Vec<InScope> {
        let mut found: Vec<InScope> = Vec::new();
        for line in touched {
            match found.iter_mut().find(|one| one.scope == line.scope) {
                Some(one) => one.lines += 1,
                None => found.push(InScope {
                    scope: line.scope.clone(),
                    file: line.id.file.clone(),
                    line: line.line,
                    lines: 1,
                }),
            }
        }
        found
    }
}

impl fmt::Display for InScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.scope, self.file)?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        match self.lines - 1 {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

impl Scopes {
    /// The settings of the build folder; none where it holds no such file.
    pub fn of(build: &Build) -> Result<Option<Scopes>, ConfigError> {
        build.read_if_there(SCOPES)
    }

    /// Refused where a scope rule of `routing` names a scope that the build folder's settings lack.
    pub fn check(build: &Build, routing: &Routing) -> Result<(), ConfigError> {
        let named = routing.scopes.iter().map(|rule| &rule.scope);
        let held: Vec<String> = Scopes::of(build)?
            .iter()
            .flat_map(|scopes| &scopes.scope)
            .map(|scope| scope.name.to_string())
            .collect();
        ConfigError::unless_known("scope of a scope rule", named, &held)
    }

    /// Whether one of them has this name.
    pub fn holds(&self, name: &ScopeName) -> bool {
        self.scope.iter().any(|scope| scope.name == *name)
    }

    /// Whether a scope reads the file at `path`.
    pub fn reads(&self, path: &str) -> bool {
        self.scope.iter().any(|scope| scope.reads(path, &self.skip))
    }

    /// The lines that put the change of `files` in a scope, in the settings' order. A scope compares only the lines it
    /// reads: what moves in from anywhere else is new to it.
    pub fn scopes(&self, files: &[ChangedFile<'_>]) -> Vec<Touched> {
        let lines = Line::all(files.iter().map(|file| file.patch));
        let texts: Vec<Sides<Vec<&str>>> = (0..)
            .zip(files)
            .map(|(at, file)| {
                Sides::of(file.text, lines.iter().filter(|line| line.file == at))
            })
            .collect();
        let tests: Vec<Sides<Items>> =
            texts.iter().map(|text| text.items(&self.tests)).collect();
        let mut found = Vec::new();
        for scope in &self.scope {
            let read: Vec<bool> = files
                .iter()
                .map(|file| scope.reads(file.path, &self.skip))
                .collect();
            let within: Option<Vec<Sides<Items>>> = scope
                .within
                .as_ref()
                .map(|marks| texts.iter().map(|text| text.items(marks)).collect());
            let stands = |items: &[Sides<Items>], line: &Line<'_>| {
                items.get(line.file).is_some_and(|items| items.hold(line))
            };
            let reads = |line: &Line<'_>| {
                read.get(line.file).is_some_and(|read| *read)
                    && !self.comment.0.is_match(line.text)
                    && !stands(&tests, line)
                    && within.as_deref().is_none_or(|within| stands(within, line))
            };
            let (added, removed): (Vec<_>, Vec<_>) =
                Line::unmoved(lines.iter().copied().filter(reads).collect())
                    .into_iter()
                    .partition(|line| line.added);
            let told = scope
                .added
                .told_by(&added, &removed)
                .chain(scope.removed.told_by(&removed, &added));
            let told: Vec<&Line<'_>> = told
                .filter(|line| !scope.unless.0.is_match(line.text))
                .collect();
            if told.len() >= scope.lines {
                found.extend(told.into_iter().filter_map(|line| {
                    let ChangedFile { path, text, .. } = files.get(line.file)?;
                    Some(Touched {
                        scope: scope.name.clone(),
                        id: match line.added {
                            true => CallId::of(path, text, line.at)?,
                            false => CallId::removed(path, line, &lines),
                        },
                        line: line.added.then_some(line.at),
                    })
                }));
            }
        }
        found
    }
}

impl Scope {
    /// Whether it reads the file at `path`, when the settings leave out `skip`.
    fn reads(&self, path: &str, skip: &AnyOf) -> bool {
        self.files.0.is_match(path)
            && !self.skip.as_ref().unwrap_or(skip).0.is_match(path)
    }
}
