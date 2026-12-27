//! What the compiler says of a crate: its items, and whom each of them uses. The clippy of every compiler version writes
//! this one form, so whoever reads it needs to know no version.

#![deny(dead_code)]
#![deny(missing_docs)]

use serde::{
    Deserialize,
    Serialize,
};
use std::collections::HashMap;

mod code;

pub use code::Code;

/// What makes the facts, by a digest of the code that this program was built with: a clippy writes its own into them, and
/// whoever reads them takes those of its own code alone.
pub const CODE: &str = env!("CO_FACTS_CODE");
/// The variable that names to a clippy the code that its facts are read by: for another one cargo has it read a crate anew.
pub const MAKER: &str = "CO_MAKER";
/// The ending of the file, which stands beside what the compiler made of the crate.
pub const ENDING: &str = "facts";

/// A crate as it was compiled, its tests in it or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// Who made them: the [`CODE`] of the clippy.
    pub maker: String,
    /// The crate's name, as code writes it.
    pub name: String,
    /// The compiler's version.
    pub compiler: String,
    /// The paths, each once: elsewhere stands the number of one.
    pub paths: Vec<String>,
    /// The files of its code, as the compiler was given them.
    pub files: Vec<String>,
    /// Its functions, constants, types and traits, by their place.
    pub items: Vec<Item>,
    /// What its files hold and it leaves out: code for another system, for tests, or under a feature that is off.
    pub left_out: Vec<LeftOut>,
    /// What the lints find that need to see one crate alone.
    pub finds: Vec<Find>,
    /// The types of its program that serde writes and reads.
    pub stored: Vec<Stored>,
    /// The code of its files in pieces, those that follow one another in one list.
    pub runs: Vec<Run>,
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

/// A type that serde writes and reads.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stored {
    /// The file, as the compiler was given it.
    pub file: String,
    /// Its path from its crate's name on.
    pub path: String,
    /// Whether it refuses a field that it does not know.
    pub strict: bool,
    /// Whether it reads a kind that it does not know.
    pub takes_any_kind: bool,
    /// Its fields.
    pub fields: Vec<StoredField>,
    /// Each of its kinds, with the line.
    pub kinds: Vec<(String, u32)>,
}

/// A field that serde writes and reads.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StoredField {
    /// Its name, or its number where it has none.
    pub name: String,
    /// The kind it belongs to.
    pub kind: Option<String>,
    /// Its line, from 1.
    pub line: u32,
    /// Whether the type does not read without it.
    pub required: bool,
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
    /// How many words it has.
    pub words: u32,
    /// What two pieces of the same words have in common.
    pub mark: u64,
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
    /// The traits of other packages that a type derives, each by its path's number.
    pub derives: Vec<u32>,
    /// Whether it is a test or serves tests alone.
    pub test: bool,
    /// Whether it may run though no code names it: a trait asks for it, a macro made it, an attribute gives it to a
    /// framework, or it is there under a feature for tests.
    pub handed: bool,
    /// The trait's item that it stands for in an `impl`, by its path's number.
    pub implements: Option<u32>,
    /// Whom it uses, each once for each line.
    pub uses: Vec<Use>,
    /// Whom each of its loops over items calls for one of them: not what a loop inside it calls, nor what it starts to run
    /// beside it. A loop whose number of items the code says is none.
    pub loops: Vec<Vec<Use>>,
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
