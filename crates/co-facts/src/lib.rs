//! What the compiler says of a crate: its items, and whom each of them uses. The clippy of every compiler version writes
//! this one form, so whoever reads it needs to know no version.

#![deny(dead_code)]
#![deny(missing_docs)]

use serde::{
    Deserialize,
    Serialize,
};

/// The number of the form below, raised with each change of it.
pub const FORM: u32 = 1;
/// The ending of the file, which stands beside what the compiler made of the crate.
pub const ENDING: &str = "facts";

/// A crate as it was compiled, its tests in it or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// The number of the form.
    pub form: u32,
    /// The crate's name, as code writes it.
    pub name: String,
    /// The compiler's version.
    pub compiler: String,
    /// Its functions, constants, types and traits, by their place.
    pub items: Vec<Item>,
}

/// A function, a constant, a type or a trait.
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
    /// Its path from its crate's name on, the same in each crate that names it.
    pub path: String,
    /// What it is.
    pub kind: Kind,
    /// Whether it is a test or serves tests alone.
    pub test: bool,
    /// The path of the trait's item that it stands for in an `impl`.
    pub implements: Option<String>,
    /// Whom it uses, each once for each line.
    pub uses: Vec<Use>,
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
}

/// An item that another one uses.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Use {
    /// Its path.
    pub path: String,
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

impl Facts {
    /// The facts as a file holds them.
    pub fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    /// The facts that `bytes` hold.
    pub fn read(bytes: &[u8]) -> serde_json::Result<Facts> {
        serde_json::from_slice(bytes)
    }
}
