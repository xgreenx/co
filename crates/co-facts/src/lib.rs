//! What the compiler says of a crate: its items, and whom each of them uses. The clippy of every compiler version writes
//! this one form, so whoever reads it needs to know no version.

#![deny(dead_code)]
#![deny(missing_docs)]

use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::HashMap,
    io::Read,
};

mod blocks;
mod cases;
mod code;
pub mod flow;

pub use blocks::{
    Block,
    Blocks,
    Stands,
};
pub use cases::SerdeCase;
pub use code::Code;

/// What makes the facts, by a digest of the code that this program was built with: a clippy writes its own into them, and
/// whoever reads them takes those of its own code alone.
pub const CODE: &str = env!("CO_FACTS_CODE");
/// The variable that names to a clippy the code that its facts are read by: for another one cargo has it read a crate anew.
pub const MAKER: &str = "CO_MAKER";
/// The ending of the file, which stands beside what the compiler made of the crate.
pub const ENDING: &str = "facts";

/// The word by which a clippy only parses the files that its standard input names, by a [`ParseAsk`], and answers with a
/// [`Parsed`].
pub const PARSES: &str = "--co-parses";

/// Files to be parsed, whatever crate they are of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseAsk {
    /// The edition of their code, such as `2024`.
    pub edition: String,
    /// They, by the folder that the clippy starts in.
    pub files: Vec<String>,
}

impl ParseAsk {
    /// The ask as a clippy is given it.
    pub fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    /// The ask that `given` holds.
    pub fn read(given: impl Read) -> serde_json::Result<ParseAsk> {
        serde_json::from_reader(given)
    }
}

/// What files hold as they are written, read without their crate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parsed {
    /// Those that are code.
    pub files: Vec<String>,
    /// What the lints find in them that need no type and no name's meaning.
    pub finds: Vec<Find>,
    /// Their code in pieces, those that follow one another in one list.
    pub runs: Vec<Run>,
    /// Their constants whose values are written out.
    pub values: Vec<Written>,
    /// Those that do not parse, or that are not there.
    pub unread: Vec<String>,
}

impl Parsed {
    /// The answer as a clippy gives it.
    pub fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    /// The answer that `bytes` hold.
    pub fn read(bytes: &[u8]) -> serde_json::Result<Parsed> {
        serde_json::from_slice(bytes)
    }

    /// Takes in what `more` files hold.
    pub fn join(&mut self, more: Parsed) {
        self.files.extend(more.files);
        self.finds.extend(more.finds);
        self.runs.extend(more.runs);
        self.values.extend(more.values);
        self.unread.extend(more.unread);
    }
}

/// A crate as it was compiled, its tests in it or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// Who made them: the [`CODE`] of the clippy.
    pub maker: String,
    /// The crate's name, as code writes it.
    pub name: String,
    /// The compiler's version.
    pub compiler: String,
    /// Whether it was compiled with its tests.
    pub with_tests: bool,
    /// The folder below the build's `incremental` from which the compiler takes up its work on it; none where it keeps none.
    pub incremental: Option<String>,
    /// The paths, and the names of variants and fields, each once: elsewhere stands the number of one.
    pub paths: Vec<String>,
    /// The files of its code, as the compiler was given them.
    pub files: Vec<String>,
    /// Its functions, constants, types and traits, by their place.
    pub items: Vec<Item>,
    /// What its files hold and it leaves out: code for another system, for tests, or under a feature that is off.
    pub left_out: Vec<LeftOut>,
    /// The words of the code that a `cfg` leaves out of it, each once, but for what is there for tests alone.
    pub off: Vec<String>,
    /// What the lints find that need to see one crate alone.
    pub finds: Vec<Find>,
    /// Its functions that may belong on the type of their first parameter.
    pub free: Vec<Free>,
    /// The code of its files in pieces, those that follow one another in one list.
    pub runs: Vec<Run>,
    /// Its constants whose values are written out, but for those of its tests.
    pub values: Vec<Written>,
    /// Where a person or another program starts its functions.
    pub opens: Vec<Opens>,
    /// The types whose names clap or serde reads from outside; none in a crate that is compiled with its tests.
    pub shapes: Vec<Shape>,
    /// The code of its functions, in a file of its own; none where nobody asked for it.
    pub flow: Option<flow::Flow>,
}

/// Texts that follow one another in code, a comma between each two.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Said {
    /// They.
    pub texts: Vec<String>,
    /// Whether a list begins with them.
    pub leads: bool,
}

/// A place at which a person or another program starts a function.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Opens {
    /// The function, each by its path's number: the first of them that is known.
    pub by: Vec<u32>,
    /// What starts it.
    pub to: Opened,
    /// What it is known by, where that is not the function's name.
    pub name: Option<String>,
    /// The path or the option in it, which a test may name.
    pub path: Option<String>,
}

/// A function of another crate that is handed one of ours.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Taker {
    /// Its crate, as code writes it.
    pub package: String,
    /// Its name.
    pub name: String,
    /// The text that it is given first, where the compiler knows it.
    pub first: Option<String>,
}

impl Taker {
    /// The crates of the language itself, whose functions run at once what they are handed.
    pub const LANGUAGE: [&str; 3] = ["alloc", "core", "std"];
    /// The functions of `std::thread` that do not. They alone are told of those crates.
    pub const OF_THREADS: [&str; 2] = ["spawn", "spawn_scoped"];
}

/// What starts a function.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Opened {
    /// A server, for a request.
    Route,
    /// A function that it is handed to: whoever knows that one tells what it does with it.
    Taker(Taker),
    /// Another program or language, by its name.
    Export,
    /// A person who gives an option, which the function hands to clap.
    Option,
}

/// A type that clap or serde reads.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Shape {
    /// The file, as the compiler was given it.
    pub file: String,
    /// The line of its name, from 1.
    pub line: u32,
    /// Its name.
    pub name: String,
    /// Its path from its crate's name on.
    pub path: String,
    /// The traits of clap and serde that it derives, `Serialize` beside another one alone.
    pub derives: Vec<String>,
    /// Whether it is an enum.
    pub is_enum: bool,
    /// What its attributes give, each by its name.
    pub given: Vec<Given>,
    /// Its fields; none of an enum.
    pub fields: Vec<ShapeField>,
    /// Its variants.
    pub variants: Vec<ShapeVariant>,
}

/// A variant of a type that clap or serde reads.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ShapeVariant {
    /// Its name.
    pub name: String,
    /// The line of its name, from 1.
    pub line: u32,
    /// What its attributes give, each by its name.
    pub given: Vec<Given>,
    /// Its fields.
    pub fields: Vec<ShapeField>,
}

/// A field of a type that clap or serde reads.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ShapeField {
    /// Its name; none where it has a number alone.
    pub name: Option<String>,
    /// The line of its name, from 1.
    pub line: u32,
    /// Its type, as it is written.
    pub of: String,
    /// The types that are named in it, by their paths.
    pub holds: Vec<String>,
    /// What its attributes give, each by its name.
    pub given: Vec<Given>,
}

/// An attribute, or one word in its brackets.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Given {
    /// The word, such as `rename`.
    pub word: String,
    /// All of it, without its blanks.
    pub text: String,
    /// Each text behind its `=`: one alone, or those of a list.
    pub texts: Vec<String>,
    /// What stands in its own brackets.
    pub within: Vec<Given>,
}

/// A place that a lint asks about.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Find {
    /// The file, as the compiler was given it.
    pub file: String,
    /// The line, from 1.
    pub line: u32,
    /// The lint's name.
    pub lint: String,
    /// What it is known by in its file where its line moves.
    pub key: String,
    /// One sentence that says what was found.
    pub says: String,
}

/// A function of no type, whose first parameter is a value of a type that has a name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Free {
    /// The file, as the compiler was given it.
    pub file: String,
    /// The line of its name, from 1.
    pub line: u32,
    /// Its name.
    pub name: String,
    /// The type of its first parameter.
    pub takes: Held,
    /// Whether it borrows that.
    pub lent: bool,
    /// The types that its answer holds; none where one of them has no name, as what a trait stands for.
    pub gives: Option<Vec<Held>>,
}

impl Free {
    /// Which type it belongs on, in a sentence, where `is_value` tells the types that hold a value alone; none where it is
    /// right as it is.
    pub fn belongs(&self, is_value: impl Fn(&Held) -> bool) -> Option<String> {
        // One that takes a value and gives another makes it from the first.
        let makes = || {
            !self
                .gives
                .as_ref()
                .is_some_and(|held| held.iter().all(&is_value))
        };
        if is_value(&self.takes) || (!self.lent && makes()) {
            return None;
        }
        let path = &self.takes.path;
        let on = path.rsplit("::").next().unwrap_or(path);
        Some(format!(
            "fn {} belongs on {on}: make it a method, or a trait's where the type is another crate's",
            self.name
        ))
    }
}

/// A type of a value.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Held {
    /// Its path from its crate's name on.
    pub path: String,
    /// Whether it is another package's and holds a value alone, as a text, a number or a list does.
    pub is_value: bool,
}

/// Statements, or items, that follow one another in one list.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Run {
    /// The file, as the compiler was given it.
    pub file: String,
    /// They, in their order.
    pub pieces: Vec<Piece>,
}

/// A statement or an item, by its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Piece {
    /// Its first line, from 1.
    pub first: u32,
    /// Its last line.
    pub last: u32,
    /// How many of its lines a trait gives: those of the methods' signatures in an `impl` of that trait.
    pub head: u32,
    /// How many words it has, without those that a trait gives.
    pub words: u32,
    /// What two pieces of the same words have in common.
    pub mark: u64,
}

/// A constant whose value is written out: it names nothing else.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Written {
    /// The file, as the compiler was given it.
    pub file: String,
    /// The line of its name, from 1.
    pub line: u32,
    /// Its name, behind that of the type or trait it belongs to.
    pub name: String,
    /// Its value as code writes it, however its lines are broken; of a long one how it begins and a mark of all of it.
    pub value: String,
    /// Whether a text stands in it; else it is a number, or a list of some.
    pub has_text: bool,
}

/// An item that the compiler left out.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LeftOut {
    /// The file, as the compiler was given it.
    pub file: String,
    /// The line of its name, from 1.
    pub line: u32,
    /// Its first line, that of its comment and attributes.
    pub first: u32,
    /// Its last line.
    pub last: u32,
    /// Its name, behind that of the type or trait it belongs to.
    pub name: String,
    /// Whether it is there for tests alone.
    pub test: bool,
}

/// A function, a constant, a type, a trait or a macro.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Item {
    /// The file, as the compiler was given it.
    pub file: String,
    /// The line of its name, from 1. What a macro makes stands where the macro is called.
    pub line: u32,
    /// Its first line, that of its comment and attributes.
    pub first: u32,
    /// Its last line.
    pub last: u32,
    /// Its path from its crate's name on, the same in each crate that names it, by its number.
    pub path: u32,
    /// Its place in its crate, as an indexer of code writes it: `duty/impl#[Drill][Duty]pass().`.
    pub place: String,
    /// What it is.
    pub kind: Kind,
    /// The variants of an enum.
    pub variants: Vec<Variant>,
    /// The fields of a struct, a union or an enum's variants, those without a name left out.
    #[serde(default)]
    pub fields: Vec<Field>,
    /// The traits of other packages that a type derives, each by its path's number.
    pub derives: Vec<u32>,
    /// Whether it is written as `pub`.
    pub public: bool,
    /// The text that a constant holds.
    pub text: Option<String>,
    /// The texts that are written in it or that a macro makes it of; of a trait those of its functions stand with them.
    pub says: Vec<Said>,
    /// Whether it may run though no code names it: a trait asks for it, a macro made it, or an attribute gives it to a
    /// framework.
    pub handed: bool,
    /// The condition under which it and each module around it is there; none where that asks for no feature.
    pub needs: Option<Condition>,
    /// The trait's item that it stands for in an `impl`, by its path's number.
    pub implements: Option<u32>,
    /// Whom it uses, each once for each line.
    pub uses: Vec<Use>,
    /// The variants and fields that its code names, each once for each line.
    #[serde(default)]
    pub parts: Vec<PartUse>,
    /// A digest of what its names from the standard library mean, by their paths: `uses` leaves them out.
    #[serde(default)]
    pub standard: u64,
    /// Whom each of its loops over items calls for one of them and waits for: not what a loop inside it calls, nor what may
    /// end the loop. They stand in the order in which they end. A loop whose number of items the code says is none.
    pub loops: Vec<Vec<LoopCall>>,
}

/// A condition of `cfg`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Condition {
    /// Each of these holds.
    All(Vec<Condition>),
    /// One of these holds.
    Any(Vec<Condition>),
    /// The crate is compiled with its tests.
    Test,
    /// The feature of this name is on.
    Feature(String),
    /// Anything else, such as a system.
    Other,
}

/// A variant of an enum.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Variant {
    /// Its name.
    pub name: String,
    /// The line of its name, from 1.
    pub line: u32,
    /// Its first line, that of its comment and attributes.
    pub first: u32,
    /// Its last line.
    pub last: u32,
}

/// A field of a type.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Field {
    /// Its name below its type, that of an enum's behind the variant: `Push::lines`.
    pub name: String,
    /// The line of its name, from 1.
    pub line: u32,
}

/// A variant or a field that an item names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PartUse {
    /// The number of its type's path.
    pub of: u32,
    /// The number of its name below its type, which stands among the paths.
    pub name: u32,
    /// The line, from 1.
    pub line: u32,
}

/// What an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    /// A function or a method.
    Function,
    /// A constant or a static.
    Constant,
    /// A struct, an enum, a union or another name of a type.
    Type,
    /// A trait.
    Trait,
    /// A macro.
    Macro,
}

/// An item that another one uses.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Use {
    /// Its path's number.
    pub path: u32,
    /// The line, from 1.
    pub line: u32,
    /// How.
    pub how: How,
    /// Whether each run of the item comes to it: it stands behind no condition, in no closure or loop, and after no
    /// `return` but one of an error.
    pub sure: bool,
    /// Whether it is a function that runs there, or that whoever is handed it may run; not a type, a constant or a macro.
    pub called: bool,
}

/// A call that a loop makes for each of its items.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LoopCall {
    /// What it calls.
    pub calls: Use,
    /// The variables that it is given and that each turn of the loop has anew, its item among them: a number for each, by
    /// which the calls of one loop share it.
    pub given: Vec<u32>,
    /// Whether it is given what a turn before set, so that it has to wait for that one.
    pub carried: bool,
}

/// How an item is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum How {
    /// By itself: a call, or a value that is read.
    Named,
    /// By its trait, on a type that only the running program knows: any type's own one may be meant.
    Trait,
    /// By another crate's function that is handed the type, as `to_string` runs its `fmt`.
    Through,
    /// By a value of the type.
    Held,
}

/// Numbers paths as they are met.
#[derive(Debug, Default)]
pub struct Paths {
    numbers: HashMap<String, u32>,
}

impl Paths {
    /// The number of `path`.
    pub fn number(&mut self, path: String) -> u32 {
        // A crate has fewer names than 2³²: the compiler itself numbers them so.
        let next = u32::try_from(self.numbers.len()).unwrap_or(u32::MAX);
        *self.numbers.entry(path).or_insert(next)
    }
}

impl From<Paths> for Vec<String> {
    fn from(paths: Paths) -> Vec<String> {
        let mut paths: Vec<(String, u32)> = paths.numbers.into_iter().collect();
        paths.sort_unstable_by_key(|(_, number)| *number);
        paths.into_iter().map(|(path, _)| path).collect()
    }
}

impl Facts {
    /// The path of a number.
    pub fn path(&self, number: u32) -> Option<&str> {
        let number = usize::try_from(number).ok()?;
        self.paths.get(number).map(String::as_str)
    }

    /// The facts as a file holds them.
    pub fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    /// The facts that `bytes` hold.
    pub fn read(bytes: &[u8]) -> serde_json::Result<Facts> {
        serde_json::from_slice(bytes)
    }
}
