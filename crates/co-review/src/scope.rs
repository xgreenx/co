//! `scopes.toml`: what a change touches, such as SQL, a lock or a public item, told by its changed lines.

mod library;

use std::{
    collections::{
        BTreeSet,
        HashSet,
    },
    ops::Range,
};

use co_core::{
    Build,
    ConfigError,
    InScope,
    Routing,
    ScopeName,
};
use regex::Regex;
use serde::Deserialize;

pub use self::library::HeadFiles;
use self::library::Packages;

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
    /// It holds for the source of a library that is published alone, as the nearest manifest with a `[package]` tells.
    #[serde(default)]
    library: bool,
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

impl Touched {
    /// What of `touched` stands under each `key` of a line, once, in its order.
    fn by<K: PartialEq>(
        touched: &[Touched],
        key: impl Fn(&Touched) -> K,
    ) -> Vec<InScope> {
        let mut found: Vec<(K, InScope)> = Vec::new();
        for line in touched {
            let of = key(line);
            match found.iter_mut().find(|(one, _)| *one == of) {
                Some((_, one)) => one.lines += 1,
                None => found.push((
                    of,
                    InScope {
                        scope: line.scope.clone(),
                        file: line.id.file.clone(),
                        line: line.line,
                        lines: 1,
                        texts: None,
                    },
                )),
            }
        }
        found.into_iter().map(|(_, one)| one).collect()
    }

    /// Each scope of `touched` once, with its first line.
    pub(crate) fn scopes(touched: &[Touched]) -> Vec<InScope> {
        Touched::by(touched, |line| line.scope.clone())
    }

    /// Each scope of `touched` once for each of its files, with the first line there and known by its lines.
    pub(crate) fn places(touched: &[Touched]) -> Vec<InScope> {
        let key = |line: &Touched| (line.scope.clone(), line.id.file.clone());
        let places = Touched::by(touched, key).into_iter();
        places
            .map(|place| {
                let own = |line: &&Touched| {
                    key(line) == (place.scope.clone(), place.file.clone())
                };
                let texts = touched.iter().filter(own).map(|line| {
                    let side = if line.line.is_some() { '+' } else { '-' };
                    format!("{side}{}", line.id.text)
                });
                let texts = texts.collect();
                place.known_by(texts)
            })
            .collect()
    }
}

impl Scopes {
    /// The settings of the build folder; none where it holds no such file.
    pub fn of(build: &Build) -> Result<Option<Scopes>, ConfigError> {
        build.read_if_there(SCOPES)
    }

    /// Refused where a scope rule of `routing` names a scope that the build folder's settings lack.
    pub fn check(build: &Build, routing: &Routing) -> Result<(), ConfigError> {
        let named: Vec<String> = routing
            .scopes
            .iter()
            .map(|rule| rule.scope.to_string())
            .collect();
        let held: Vec<String> = Scopes::of(build)?
            .iter()
            .flat_map(|scopes| &scopes.scope)
            .map(|scope| scope.name.to_string())
            .collect();
        ConfigError::unless_known("scope of a scope rule", &named, &held)
    }

    /// Those of them that `named` holds.
    pub(crate) fn only(mut self, named: &[&ScopeName]) -> Scopes {
        self.scope.retain(|scope| named.contains(&&scope.name));
        self
    }

    /// Whether one of them has this name.
    pub fn holds(&self, name: &ScopeName) -> bool {
        self.scope.iter().any(|scope| scope.name == *name)
    }

    /// Whether a scope reads the file at `path`.
    pub fn reads(&self, path: &str) -> bool {
        self.scope.iter().any(|scope| scope.reads(path, &self.skip))
    }

    /// The files beside a change of `paths` that tell whether one is the source of a library: the manifests and libraries
    /// above each that a scope of libraries reads. Read with the change, they go to [`Scopes::scopes`].
    pub fn telling<'p>(
        &self,
        paths: impl IntoIterator<Item = &'p str>,
    ) -> BTreeSet<String> {
        let libraries: Vec<&Scope> =
            self.scope.iter().filter(|scope| scope.library).collect();
        let read = paths
            .into_iter()
            .filter(|path| libraries.iter().any(|scope| scope.reads(path, &self.skip)));
        read.flat_map(Packages::telling).collect()
    }

    /// The lines that put the change of `files` in a scope, in the settings' order. A scope compares only the lines it
    /// reads: what moves in from anywhere else is new to it. A scope of libraries holds where `beside`, the texts of
    /// [`Scopes::telling`], says that a line's file is one.
    pub fn scopes(&self, files: &[ChangedFile<'_>], beside: &HeadFiles) -> Vec<Touched> {
        let packages = Packages::of(beside);
        let libraries: Vec<bool> = match self.scope.iter().any(|scope| scope.library) {
            true => files
                .iter()
                .map(|file| packages.library(file.path))
                .collect(),
            false => Vec::new(),
        };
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
            let library = |line: &&Line<'_>| {
                !scope.library || libraries.get(line.file).is_some_and(|library| *library)
            };
            let told: Vec<&Line<'_>> = told
                .filter(|line| !scope.unless.0.is_match(line.text))
                .filter(library)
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
