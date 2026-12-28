//! The functions and constants that nothing outside tests names.

use crate::{
    Compiled,
    Files,
    Place,
    index::Item,
    testcode::TestFiles,
    texts::MOST_TEXT,
};
use co_core::RunError;
use co_facts::Find;
use serde::{
    Deserialize,
    Serialize,
};
use std::collections::{
    HashMap,
    HashSet,
};

/// The lint's name.
const LINT: &str = "no-caller";

/// The words of the code outside tests that was not read, where a crate is missing: what a function there calls is not known.
pub(crate) enum Elsewhere {
    /// They.
    Words(HashSet<String>),
    /// The code takes more than is read.
    TooMuch,
}

impl Elsewhere {
    /// Those of the commit of `files`, of which `compiled` was read.
    pub(crate) fn of(
        compiled: &Compiled,
        files: &Files<'_>,
        tests: &TestFiles,
    ) -> Result<Elsewhere, RunError> {
        if compiled.unread.is_empty() && compiled.apart.is_empty() {
            return Ok(Elsewhere::Words(HashSet::new()));
        }
        let facts = compiled.facts.values().flatten();
        let read: HashSet<&str> = facts
            .flat_map(|facts| facts.files.iter().map(String::as_str))
            .collect();
        let paths = files.paths()?;
        let unread = paths.iter().map(String::as_str).filter(|path| {
            path.ends_with(".rs") && !read.contains(path) && !tests.hold(path)
        });
        let Some(texts) = files.texts_within(unread, MOST_TEXT)? else {
            return Ok(Elsewhere::TooMuch);
        };
        let is_none = |letter: char| !letter.is_alphanumeric() && letter != '_';
        let words = texts.values().flat_map(|text| text.split(is_none));
        Ok(Elsewhere::Words(words.map(str::to_owned).collect()))
    }

    fn holds(&self, name: &str) -> bool {
        match self {
            Elsewhere::Words(words) => words.contains(name),
            Elsewhere::TooMuch => true,
        }
    }
}

/// A function or constant that nothing outside tests names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Uncalled {
    at: Place,
    name: String,
}

impl Uncalled {
    /// Those among `items` that somebody has to name for them to run: none is a type, an entry point or a test's, and none
    /// stands at one of the places `handed`, which others call. None is told of a package that no program uses, by what
    /// `served` says of each item: tests use it, or other projects. None is told either of one that is `named` in code that was
    /// not read.
    pub(crate) fn among(
        (items, served): (&[Item], &[bool]),
        handed: &HashSet<(&str, u32)>,
        named: &Elsewhere,
    ) -> Vec<Uncalled> {
        let uncalled = (0..).zip(items).filter(|(number, own)| {
            let name = own.name.rsplit("::").next().unwrap_or_default();
            !own.is_type
                && !own.test
                && !own.off
                && own.entry.is_none()
                && !["main", "_"].contains(&name)
                && !own.is_called(*number, items)
                && !named.holds(name)
                && !handed.contains(&(own.at.file.as_str(), own.at.line))
                && served.get(*number as usize).is_some_and(|served| *served)
        });
        let mut uncalled: Vec<Uncalled> = uncalled
            .map(|(_, own)| Uncalled {
                at: own.at.clone(),
                name: own.name.clone(),
            })
            .collect();
        uncalled.sort_unstable();
        uncalled
    }

    /// Of `after` those that a change brings, where `stands` are the items with it and `stood` those without: the new ones,
    /// and the ones whose last caller it takes out. An item that nobody called before either is no news, also where it
    /// stood in another file.
    pub(crate) fn since(
        after: &[Uncalled],
        stands: &[Item],
        stood: &[Item],
    ) -> Vec<Find> {
        let mut called: HashMap<(&str, &str), bool> = HashMap::new();
        for (number, item) in (0..).zip(stood).filter(|(_, item)| !item.off) {
            *called.entry(item.file_and_name()).or_default() |=
                item.is_called(number, stood);
        }
        let stands: HashSet<(&str, &str)> =
            stands.iter().map(Item::file_and_name).collect();
        let moved: HashSet<&str> = called
            .iter()
            .filter(|(place, called)| !**called && !stands.contains(*place))
            .map(|((_, name), _)| *name)
            .collect();
        let finds = after.iter().filter_map(|Uncalled { at, name }| {
            let says = match called.get(&(at.file.as_str(), name.as_str())) {
                Some(false) => return None,
                Some(true) => {
                    format!("the change takes the last caller of `{name}` outside tests")
                }
                None if moved.contains(name.as_str()) => return None,
                None => format!("nothing outside tests calls the new `{name}`"),
            };
            Some(Find {
                file: at.file.clone(),
                line: at.line,
                lint: LINT.to_owned(),
                key: name.clone(),
                says,
            })
        });
        finds.collect()
    }
}

impl Item {
    /// Its file and its name, which stay where its line moves.
    fn file_and_name(&self) -> (&str, &str) {
        (&self.at.file, &self.name)
    }

    /// Whether one of `items` outside tests names it, the item `number` of them.
    fn is_called(&self, number: u32, items: &[Item]) -> bool {
        self.callers.iter().any(|call| {
            let by = items.get(call.by as usize);
            call.by != number && by.is_some_and(|by| !by.test)
        })
    }
}
