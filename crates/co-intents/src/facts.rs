//! What the compiler says of a crate's functions: the form that the driver writes by its type `Out`, a file of JSON for
//! each crate.

use serde::{
    Deserialize,
    de::IgnoredAny,
};
use std::{
    fs,
    io,
    panic,
    path::{
        Path,
        PathBuf,
    },
    thread,
};
use thiserror::Error;

/// Why a folder of facts is not read.
#[derive(Debug, Error)]
pub enum Unread {
    /// A file or the folder cannot be read.
    #[error("{}: {source}", path.display())]
    File {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A file holds something else than facts.
    #[error("{} holds no facts: {source}", path.display())]
    Form {
        /// Which.
        path: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// No file in it ends with `.json`.
    #[error("{} holds no file of facts", .0.display())]
    Empty(PathBuf),
}

/// What the compiler says of one crate.
#[derive(Debug, Deserialize)]
pub struct CrateFacts {
    #[serde(rename = "krate")]
    pub(crate) name: String,
    #[serde(rename = "funcs")]
    pub(crate) bodies: Vec<Body>,
    #[serde(rename = "adts")]
    pub(crate) types: Vec<Type>,
}

impl CrateFacts {
    /// The facts that the files of `folder` hold, by the files' names.
    pub fn read(folder: &Path) -> Result<Vec<Self>, Unread> {
        let mut files = fs::read_dir(folder)
            .and_then(|all| {
                all.map(|one| Ok(one?.path()))
                    .collect::<io::Result<Vec<_>>>()
            })
            .map_err(|source| Unread::File {
                path: folder.to_owned(),
                source,
            })?;
        files.retain(|file| file.extension().is_some_and(|ending| ending == "json"));
        files.sort();
        if files.is_empty() {
            return Err(Unread::Empty(folder.to_owned()));
        }
        // The files differ much in size, and reading them takes most of the time of a check.
        thread::scope(|scope| {
            let read: Vec<_> = files
                .iter()
                .map(|path| scope.spawn(move || Self::of_file(path)))
                .collect();
            read.into_iter()
                .map(|one| one.join().unwrap_or_else(|why| panic::resume_unwind(why)))
                .collect()
        })
    }

    fn of_file(path: &Path) -> Result<Self, Unread> {
        let bytes = fs::read(path).map_err(|source| Unread::File {
            path: path.to_owned(),
            source,
        })?;
        serde_json::from_slice(&bytes).map_err(|source| Unread::Form {
            path: path.to_owned(),
            source,
        })
    }
}

/// A struct, or an enum with its variants.
#[derive(Debug, Deserialize)]
pub(crate) struct Type {
    pub(crate) path: String,
    pub(crate) variants: Vec<Variant>,
    pub(crate) fields: Vec<Field>,
}

/// A variant of an enum.
#[derive(Debug, Deserialize)]
#[serde(from = "(String, String, IgnoredAny)")]
pub(crate) struct Variant {
    /// What stands for it where the code branches.
    pub(crate) number: String,
    pub(crate) name: String,
}

impl From<(String, String, IgnoredAny)> for Variant {
    fn from((number, name, _): (String, String, IgnoredAny)) -> Self {
        Self { number, name }
    }
}

/// A field of a struct.
#[derive(Debug, Deserialize)]
#[serde(from = "(String, IgnoredAny)")]
pub(crate) struct Field {
    pub(crate) name: String,
}

impl From<(String, IgnoredAny)> for Field {
    fn from((name, _): (String, IgnoredAny)) -> Self {
        Self { name }
    }
}

/// The code of a function or of a closure.
#[derive(Debug, Deserialize)]
pub(crate) struct Body {
    pub(crate) path: String,
    /// The function that it stands in; its own path unless it is a closure.
    pub(crate) item: String,
    pub(crate) file: String,
    pub(crate) line: u32,
    /// How many of its locals, from the second on, are what it is given.
    pub(crate) args: usize,
    /// The first is what it gives back.
    pub(crate) locals: Vec<Local>,
    /// The trait's function that it is.
    pub(crate) implements: Option<String>,
    pub(crate) blocks: Vec<Block>,
}

/// A local's name, if it has one, and its type.
#[derive(Debug, Deserialize)]
pub(crate) struct Local(pub(crate) Option<String>, pub(crate) String);

/// Writes that follow one another, and where the code goes then.
#[derive(Debug, Deserialize)]
pub(crate) struct Block {
    #[serde(rename = "s")]
    pub(crate) writes: Vec<Write>,
    #[serde(rename = "t")]
    pub(crate) end: End,
}

/// A place that is given something.
#[derive(Debug, Deserialize)]
pub(crate) struct Write {
    #[serde(rename = "d")]
    pub(crate) to: Place,
    #[serde(rename = "k")]
    pub(crate) makes: Makes,
    #[serde(rename = "s")]
    pub(crate) of: Vec<Value>,
    #[serde(rename = "n")]
    pub(crate) line: u32,
}

/// How a block ends.
#[derive(Debug, Deserialize)]
#[serde(tag = "k")]
pub(crate) enum End {
    Call(Call),
    Switch {
        on: Value,
        values: Vec<(String, usize)>,
        other: usize,
    },
    Go {
        next: Vec<usize>,
    },
    Return {},
    Dead {},
}

/// A call.
#[derive(Debug, Deserialize)]
pub(crate) struct Call {
    /// The function that the code names; empty where it runs one that it was handed.
    pub(crate) to: String,
    /// The one that runs, where the compiler knows it: of a trait's function that of the type.
    pub(crate) real: String,
    /// Whether only the running program knows which one runs.
    pub(crate) dynamic: bool,
    pub(crate) args: Vec<Value>,
    #[serde(rename = "d")]
    pub(crate) result: Place,
    pub(crate) next: Option<usize>,
    #[serde(rename = "n")]
    pub(crate) line: u32,
}

/// What an assignment does with the values that it is given.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub(crate) enum Makes {
    /// The value itself, a borrow of it or the same in another type.
    Same,
    /// A borrow.
    Borrow,
    /// A struct, or an enum's variant, by its path.
    Made(String),
    /// A closure with what it takes from around it, by the path of its code.
    Closure(String),
    /// Several values side by side.
    Tuple,
    /// The number of the variant that a value of this enum is.
    VariantOf(String),
    /// A value worked out of those given.
    Computed,
    /// What the driver does not tell.
    Untold,
}

impl From<String> for Makes {
    fn from(word: String) -> Self {
        let (word, path) = word.split_once(' ').unwrap_or((&word, ""));
        match word {
            "use" | "cast" => Self::Same,
            "ref" => Self::Borrow,
            "make" => Self::Made(path.to_owned()),
            "closure" => Self::Closure(path.to_owned()),
            "tuple" => Self::Tuple,
            "discr" => Self::VariantOf(path.to_owned()),
            "op" | "repeat" => Self::Computed,
            _ => Self::Untold,
        }
    }
}

/// Something that the code reads.
#[derive(Debug, Deserialize)]
#[serde(from = "Operand")]
pub(crate) enum Value {
    Place(Place),
    /// A constant, as the compiler prints it.
    Fixed(String),
    /// A function as a value.
    Function(String),
    Untold,
}

/// A local, or a part of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
pub(crate) struct Place {
    #[serde(rename = "l")]
    pub(crate) local: usize,
    #[serde(rename = "p", default)]
    pub(crate) steps: Vec<Step>,
}

/// A step from a value into a part of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(from = "String")]
pub(crate) enum Step {
    /// It is this variant.
    Variant(String),
    /// The field with this path: its type, its variant where that is an enum, and its name.
    Field(String),
    /// A part of a tuple, or what a closure took from around it.
    Part(usize),
}

impl From<String> for Step {
    fn from(word: String) -> Self {
        if let Some(variant) = word.strip_prefix("as ") {
            return Self::Variant(variant.to_owned());
        }
        match word.strip_prefix('.').and_then(|at| at.parse().ok()) {
            Some(at) => Self::Part(at),
            None => Self::Field(word),
        }
    }
}

/// A value as the driver writes it.
#[derive(Deserialize)]
struct Operand {
    l: Option<usize>,
    #[serde(default)]
    p: Vec<Step>,
    c: Option<String>,
    f: Option<String>,
}

impl From<Operand> for Value {
    fn from(read: Operand) -> Self {
        match read {
            Operand {
                l: Some(local), p, ..
            } => Self::Place(Place { local, steps: p }),
            Operand { f: Some(path), .. } => Self::Function(path),
            Operand { c: Some(text), .. } => Self::Fixed(text),
            _ => Self::Untold,
        }
    }
}
