//! `scopes.toml`: what a change touches, such as SQL, a lock or a public item, told by its changed lines.

use std::collections::HashSet;
use std::ops::Range;

use co_core::{Build, ConfigError, checked_text};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::lines::{AnyOf, Line, Regexp};
use crate::outside::ChangedFile;

/// The settings' name in the build folder.
const SCOPES: &str = "scopes.toml";

/// Items of a file, each as its lines from 0.
type Items = Vec<Range<usize>>;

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
    fn told_by<'a, 'l>(&'a self, mine: &'a [Line<'l>], others: &[Line<'l>]) -> impl Iterator<Item = &'a Line<'l>> {
        let kept: HashSet<&str> = others.iter().filter_map(|line| self.name_in(line.text)?).collect();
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
    /// The file.
    pub file: String,
    /// The line's number at the head, from 1; none for a removed line.
    pub line: Option<usize>,
}

impl Scopes {
    /// The settings of the build folder; none where it holds no such file.
    pub fn of(build: &Build) -> Result<Option<Scopes>, ConfigError> {
        build.read_if_there(SCOPES)
    }

    /// Whether one of them has this name.
    pub fn holds(&self, name: &ScopeName) -> bool {
        self.scope.iter().any(|scope| scope.name == *name)
    }

    /// Whether a scope reads the file at `path`.
    pub fn reads(&self, path: &str) -> bool {
        self.scope.iter().any(|scope| scope.reads(path, &self.skip))
    }

    /// The lines that put the change of `files` in a scope, in the settings' order.
    pub fn scopes(&self, files: &[ChangedFile<'_>]) -> Vec<Touched> {
        let (added, removed): (Vec<_>, Vec<_>) = Line::of(files.iter().map(|file| file.patch))
            .into_iter()
            .partition(|line| line.added);
        let texts: Vec<Vec<&str>> = files.iter().map(|file| file.text.lines().collect()).collect();
        let tests: Vec<Items> = texts.iter().map(|text| self.tests.items(text)).collect();
        let mut found = Vec::new();
        for scope in &self.scope {
            let read = |file: usize| files.get(file).filter(|file| scope.reads(file.path, &self.skip));
            let within: Vec<Option<Items>> = (0..)
                .zip(&texts)
                .map(|(file, text)| {
                    scope
                        .within
                        .as_ref()
                        .filter(|_| read(file).is_some())
                        .map(|mark| mark.items(text))
                })
                .collect();
            let stands = |line: &Line<'_>| {
                let holds = |items: &Items| items.iter().any(|item| item.contains(&(line.at.saturating_sub(1))));
                !self.comment.0.is_match(line.text)
                    && !scope.unless.0.is_match(line.text)
                    && !tests.get(line.file).is_some_and(holds)
                    && within.get(line.file).and_then(Option::as_ref).is_none_or(holds)
            };
            let told = scope
                .added
                .told_by(&added, &removed)
                .chain(scope.removed.told_by(&removed, &added));
            let told: Vec<Touched> = told
                .filter(|line| stands(line))
                .filter_map(|line| {
                    Some(Touched {
                        scope: scope.name.clone(),
                        file: read(line.file)?.path.to_owned(),
                        line: line.added.then_some(line.at),
                    })
                })
                .collect();
            if told.len() >= scope.lines {
                found.extend(told);
            }
        }
        found
    }
}

impl Scope {
    /// Whether it reads the file at `path`, when the settings leave out `skip`.
    fn reads(&self, path: &str, skip: &AnyOf) -> bool {
        self.files.0.is_match(path) && !self.skip.as_ref().unwrap_or(skip).0.is_match(path)
    }
}
