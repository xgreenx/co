//! What the compiler tells of the code beside its names, by the symbol of each item.

use crate::{
    compiled::Compiled,
    facts::{
        Crates,
        Made,
    },
    index::{
        Cut,
        EachText,
    },
    testcode::TestCode,
};
use co_facts::{
    Facts,
    How,
    LeftOut,
    Opens,
    Said,
    Shape,
};
use std::collections::{
    BTreeSet,
    HashMap,
};

/// The items of a commit as the compiler knows them.
#[derive(Debug, Default)]
pub(crate) struct Known<'c> {
    items: HashMap<String, About<'c>>,
    /// The types that clap or serde reads.
    shapes: HashMap<String, &'c Shape>,
    /// What starts a function, with the symbols of that one: the first of them that the code defines.
    pub(crate) starts: Vec<(Vec<String>, &'c Opens)>,
    /// The texts in the tests: each in its quotes, and those that follow one another with a comma between.
    pub(crate) spoken: String,
}

/// What is known of an item.
#[derive(Debug, Default)]
struct About<'c> {
    /// Whether it serves more than tests.
    serves: bool,
    public: bool,
    text: Option<&'c str>,
    /// Cargo's name for the program that holds it.
    program: Option<&'c str>,
}

/// Code that a build holds.
trait Serves {
    /// Whether what it holds of `file` serves more than tests: a build without them holds it, outside their folders.
    fn serves(&self, file: &str) -> bool;
}

impl Serves for Facts {
    fn serves(&self, file: &str) -> bool {
        !self.with_tests && !TestCode::is_beside(file)
    }
}

impl<'c> Known<'c> {
    /// What `compiled` tells, whose crates `crates` names.
    pub(crate) fn of(compiled: &'c Compiled, crates: &Crates<'_>) -> Known<'c> {
        let mut known = Known::default();
        for (number, (target, builds)) in compiled.facts.iter().enumerate() {
            for facts in builds {
                for item in &facts.items {
                    let about = known.items.entry(target.symbol(item)).or_default();
                    about.serves |= facts.serves(&item.file);
                    about.public |= item.public;
                    about.text = about.text.or(item.text.as_deref());
                    if let Made::Program(name) = &target.made {
                        about.program = Some(name);
                    }
                }
                for shape in &facts.shapes {
                    let symbol = crates.symbol(number, &shape.path, How::Held);
                    known.shapes.extend(symbol.map(|symbol| (symbol, shape)));
                }
                let starts = facts.opens.iter().map(|opens| {
                    let paths = opens.by.iter().filter_map(|path| facts.path(*path));
                    let symbols =
                        paths.filter_map(|path| crates.symbol(number, path, How::Named));
                    (symbols.collect(), opens)
                });
                known.starts.extend(starts);
            }
        }
        let all = compiled.facts.iter().flat_map(|(target, builds)| {
            let items = builds.iter().flat_map(|facts| &facts.items);
            items.map(move |item| (target, item))
        });
        for (target, item) in all {
            if known.is_test(&target.symbol(item)) {
                item.says.iter().for_each(|said| known.spoken.say(said));
            }
        }
        known
    }

    /// Whether `symbol` is there for tests alone.
    pub(crate) fn is_test(&self, symbol: &str) -> bool {
        self.items.get(symbol).is_some_and(|item| !item.serves)
    }

    /// Whether `symbol` is written as `pub`.
    pub(crate) fn is_public(&self, symbol: &str) -> bool {
        self.items.get(symbol).is_some_and(|item| item.public)
    }

    /// The text that the constant `symbol` holds.
    pub(crate) fn text(&self, symbol: &str) -> Option<&'c str> {
        self.items.get(symbol)?.text
    }

    /// Cargo's name for the program that holds `symbol`; none for code of a library.
    pub(crate) fn program(&self, symbol: &str) -> Option<&'c str> {
        self.items.get(symbol)?.program
    }

    /// The type `symbol`, where clap or serde reads it.
    pub(crate) fn shape(&self, symbol: &str) -> Option<&'c Shape> {
        self.shapes.get(symbol).copied()
    }
}

impl Compiled {
    /// What the compiler left out of each crate that holds it, each with whether it is there for tests alone.
    pub(crate) fn left_out(&self) -> Vec<(&LeftOut, bool)> {
        let all = || self.facts.values().flatten();
        let places = all().flat_map(|facts| &facts.items);
        let read: BTreeSet<(&str, u32)> =
            places.map(|item| (item.file.as_str(), item.line)).collect();
        let serves: BTreeSet<&LeftOut> = all()
            .flat_map(|facts| {
                let left_out = facts.left_out.iter();
                left_out.filter(|item| !item.test && facts.serves(&item.file))
            })
            .collect();
        let left_out: BTreeSet<&LeftOut> =
            all().flat_map(|facts| &facts.left_out).collect();
        let unread = left_out
            .into_iter()
            .filter(|item| !read.contains(&(item.file.as_str(), item.line)));
        unread.map(|item| (item, !serves.contains(item))).collect()
    }

    /// The types that clap or serde reads outside of tests.
    pub(crate) fn shapes(&self) -> Vec<Shape> {
        let shapes: BTreeSet<&Shape> = self
            .facts
            .values()
            .flatten()
            .flat_map(|facts| {
                let shapes = facts.shapes.iter();
                shapes.filter(|shape| facts.serves(&shape.file))
            })
            .collect();
        let mut shapes: Vec<Shape> = shapes.into_iter().cloned().collect();
        if self.others {
            for shape in &mut shapes {
                shape.each_text(&mut Cut::cut);
            }
        }
        shapes
    }
}

/// A text to which others are added.
trait Says {
    fn say(&mut self, said: &Said);
}

impl Says for String {
    fn say(&mut self, said: &Said) {
        self.push_str(if said.leads { "[" } else { ";" });
        for (nth, text) in said.texts.iter().enumerate() {
            self.push_str(if nth == 0 { "\"" } else { ",\"" });
            self.push_str(text);
            self.push('"');
        }
    }
}
