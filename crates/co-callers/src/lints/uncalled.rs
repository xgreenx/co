//! The functions and constants that nothing outside tests names.

use crate::{
    Compiled,
    Files,
    Place,
    index::{
        Item,
        What,
    },
    picks::LastName as _,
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
    BTreeMap,
    BTreeSet,
    HashMap,
    HashSet,
};

/// The lint's name.
const LINT: &str = "no-caller";

/// The words of code that was not read.
enum Words {
    /// They.
    Known(HashSet<String>),
    /// The code takes more than is read.
    TooMuch,
}

impl Default for Words {
    fn default() -> Words {
        Words::Known(HashSet::new())
    }
}

impl Words {
    fn hold(&self, name: &str) -> bool {
        match self {
            Words::Known(words) => words.contains(name),
            Words::TooMuch => true,
        }
    }

    /// Takes in those of `text`: also the ones in its comments and strings, and the names it declares, so a function that
    /// shares its name with one there counts as called.
    fn read(&mut self, text: &str) {
        if let Words::Known(words) = self {
            let is_none = |letter: char| !letter.is_alphanumeric() && letter != '_';
            words.extend(text.split(is_none).map(str::to_owned));
        }
    }
}

/// The words of the code outside tests that no crate was compiled from: what a function there calls is not known.
#[derive(Default)]
pub(crate) struct Elsewhere<'c> {
    /// Those that may name an item of any package: a crate is missing.
    anywhere: Words,
    /// Those of each package, by its folder: what a `cfg` leaves out, and the files that no crate reads.
    packages: BTreeMap<&'c str, Words>,
    /// The packages that each package names as its dependencies.
    uses: Option<&'c BTreeMap<String, BTreeSet<String>>>,
    /// Where each item stands that another package may name.
    public: HashSet<(&'c str, u32)>,
}

impl<'c> Elsewhere<'c> {
    /// Those of the commit of `files`, of which `compiled` was read.
    pub(crate) fn of(
        compiled: &'c Compiled,
        files: &Files<'_>,
        tests: &TestFiles,
    ) -> Result<Elsewhere<'c>, RunError> {
        let mut elsewhere = Elsewhere {
            uses: Some(&compiled.uses),
            ..Elsewhere::default()
        };
        for (target, facts) in &compiled.facts {
            let words = elsewhere.packages.entry(&target.folder).or_default();
            for facts in facts {
                if let Words::Known(words) = words
                    && !facts.with_tests
                {
                    words.extend(facts.off.iter().cloned());
                }
                let public = facts.items.iter().filter(|item| item.public);
                let places = public.map(|item| (item.file.as_str(), item.line));
                elsewhere.public.extend(places);
            }
        }
        let facts = compiled.facts.values().flatten().chain(&compiled.scripts);
        let read: HashSet<&str> = facts
            .flat_map(|facts| facts.files.iter().map(String::as_str))
            .collect();
        let paths = files.paths()?;
        let unread = paths.iter().map(String::as_str).filter(|path| {
            path.ends_with(".rs") && !read.contains(path) && !tests.hold(path)
        });
        let is_whole = compiled.unread.is_empty() && compiled.apart.is_empty();
        // Of a package that is no member of a workspace the index says so.
        let unread: Vec<&str> = unread
            .filter(|path| {
                let mut outside = compiled.outside.keys();
                !is_whole || !outside.any(|folder| path.is_below(folder))
            })
            .collect();
        let sizes = files.sizes(unread)?;
        let mut sizes: Vec<(u64, &str)> =
            sizes.into_iter().map(|(path, size)| (size, path)).collect();
        // The smallest first, so that a large one keeps as few packages as it can from being known.
        sizes.sort_unstable();
        let mut left = MOST_TEXT;
        let mut within = Vec::new();
        for (size, path) in sizes {
            match left.checked_sub(size) {
                Some(rest) => {
                    left = rest;
                    within.push(path);
                }
                None => elsewhere.words(path, is_whole, |words| *words = Words::TooMuch),
            }
        }
        for (path, text) in files.texts(within)? {
            elsewhere.words(&path, is_whole, |words| words.read(&text));
        }
        Ok(elsewhere)
    }

    /// Has `take` change the words that the file `path` belongs to: those of its package where the repository `is_whole`.
    /// One of no package belongs to none.
    fn words(&mut self, path: &str, is_whole: bool, take: impl FnOnce(&mut Words)) {
        let words = match is_whole {
            true => {
                let own = self.package_of(path);
                own.and_then(|own| self.packages.get_mut(own))
            }
            false => Some(&mut self.anywhere),
        };
        if let Some(words) = words {
            take(words);
        }
    }

    /// The folder of the package that `file` stands in.
    fn package_of(&self, file: &str) -> Option<&'c str> {
        let folders = self.packages.keys().copied();
        let around = folders.filter(|folder| file.is_below(folder));
        around.max_by_key(|folder| folder.len())
    }

    /// Whether they may name the item `name` at `at`.
    fn hold(&self, at: &Place, name: &str) -> bool {
        if self.anywhere.hold(name) {
            return true;
        }
        let Some(own) = self.package_of(&at.file) else {
            return false;
        };
        let holds = |folder: &str| {
            let words = self.packages.get(folder);
            words.is_some_and(|words| words.hold(name))
        };
        let is_public = self.public.contains(&(at.file.as_str(), at.line));
        let mut uses = self.uses.into_iter().flatten();
        holds(own)
            || is_public && uses.any(|(folder, uses)| uses.contains(own) && holds(folder))
    }
}

/// A function or constant that nothing outside tests names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Uncalled {
    at: Place,
    name: String,
}

impl Uncalled {
    /// The file that it stands in.
    pub(crate) fn file(&self) -> &str {
        &self.at.file
    }

    pub(crate) fn name_mut(&mut self) -> &mut String {
        &mut self.name
    }

    /// Those among `items` that somebody has to name for them to run: none is a type, an entry point or a test's, and none
    /// stands at one of the places `handed`, which others call. None is told of a package that no program uses, by what
    /// `served` says of each item: tests use it, or other projects. None is told either of one that may be `named` in code that
    /// was not read.
    pub(crate) fn among(
        (items, served): (&[Item], &[bool]),
        handed: &HashSet<(&str, u32)>,
        named: &Elsewhere<'_>,
    ) -> Vec<Uncalled> {
        let uncalled = (0..).zip(items).filter(|(number, own)| {
            let name = own.name.rsplit("::").next().unwrap_or_default();
            own.what != What::Type
                && !own.test
                && !own.off
                && own.entry.is_none()
                && !["main", "_"].contains(&name)
                && !own.is_called(*number, items)
                && !named.hold(&own.at, name)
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
