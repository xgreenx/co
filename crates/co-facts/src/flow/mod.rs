//! What the compiler says of a crate: the functions' code, the types, and what it left out. `T` is a text: a [`Name`] as
//! the facts are stored, and the text itself as they are read.
//!
//! They lie in a file of their own beside the other facts, so whoever needs no code of functions pays nothing for them.
//!
//! [`CrateFacts::read`] reads a folder of such files. Our clippy makes one of a repository in the repository's folder:
//!
//! ```sh
//! export CO_FLOW=1 SYSROOT="$(rustc --print sysroot)" RUSTC_WORKSPACE_WRAPPER=<the clippy>
//! cargo check --workspace --target-dir <a new folder>
//! ```
//!
//! The files end with `.flow` and lie below `debug` of that folder, each beside what cargo built of the crate. It has to be
//! a new one: cargo leaves there what it built of a crate that has another name or other features by now, and that would be
//! read beside the rest.

mod draft;
mod index;
mod purse;
mod stored;

pub use draft::Draft;
pub use index::{
    Index,
    Lists,
};
pub use stored::{
    CrateFacts,
    Name,
    NoFacts,
    Unread,
};

use serde::{
    Deserialize,
    Serialize,
};
use std::{
    hash::{
        DefaultHasher,
        Hasher as _,
    },
    path::Path,
    slice,
};

/// The variable that has a clippy write these facts too.
pub const ASKED: &str = "CO_FLOW";
/// The ending of their file, which stands beside that of the other facts.
pub const ENDING: &str = "flow";
/// The number of the form: a file of another one is not read.
pub const FORM: u32 = 11;
/// What stands behind a constant of which only the beginning is kept. The compiler prints a whole one without it.
pub const CUT: &str = "…";
/// How many bytes those of one crate may take.
pub const MOST: u64 = 64 * 1024 * 1024;

/// What a clippy that was asked for them wrote of a crate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Flow {
    /// The file whose bytes have this [`digest`].
    Written(u64),
    /// None, and why.
    Not(String),
}

/// What tells the bytes of one file from those of another.
pub fn digest(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// A place in the code: a write of a block, or the block's end, which comes behind its writes.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Spot {
    /// The number of the body.
    pub body: usize,
    /// The number of its block.
    pub block: usize,
    /// The number of the write there; how many there are, for the end.
    pub at: usize,
}

/// A struct, or an enum with its variants.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Type<T> {
    /// Its path from its crate's name on.
    pub path: T,
    /// The variants of an enum.
    #[serde(deserialize_with = "purse::list")]
    pub variants: Vec<Variant<T>>,
    /// The fields of a struct.
    #[serde(deserialize_with = "purse::list")]
    pub fields: Vec<T>,
}

impl<T> Type<T> {
    pub(crate) fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> Type<U> {
        let variants = self.variants.iter().map(|one| Variant {
            number: to(&one.number),
            name: to(&one.name),
            fields: one.fields.iter().map(&mut *to).collect(),
        });
        Type {
            variants: variants.collect(),
            path: to(&self.path),
            fields: self.fields.iter().map(to).collect(),
        }
    }
}

/// A variant of an enum.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Variant<T> {
    /// What stands for it where the code branches.
    pub number: T,
    /// Its name.
    pub name: T,
    /// The names of its fields, a number where they have none.
    #[serde(deserialize_with = "purse::list")]
    pub fields: Vec<T>,
}

/// What a body is the code of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// A function.
    Function,
    /// A closure.
    Closure,
    /// A constant or a static with a name: what it gives back is its value.
    Constant,
    /// An async function or block: the steps that whoever waits for it runs.
    Async,
}

/// What is known of a function or of a closure before its code is looked at. A path of a crate that is no library ends
/// with `@` and what the crate is, since a library and its program have one name.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Body<T> {
    /// Its path. Several bodies may have one.
    pub path: T,
    /// The function that it stands in; its own path unless it is a closure.
    pub item: T,
    /// What it is the code of.
    pub kind: Kind,
    /// The file, as the compiler was given it.
    pub file: T,
    /// Its first line, from 1.
    pub line: u32,
    /// How many of its locals, from the second on, are what it is given.
    pub args: usize,
    /// The trait's function that it is.
    pub implements: Option<T>,
    /// The struct or enum by whose trait it is that, or the one in that type or in the trait where the type is the
    /// language's; empty where there is none.
    pub of_type: Option<T>,
    /// The macro that wrote it, such as `derive(Clone)` or `vec!`.
    pub written_by: Option<T>,
}

impl<T> Body<T> {
    pub(crate) fn map<U>(&self, mut to: impl FnMut(&T) -> U) -> Body<U> {
        Body {
            path: to(&self.path),
            item: to(&self.item),
            kind: self.kind,
            file: to(&self.file),
            line: self.line,
            args: self.args,
            implements: self.implements.as_ref().map(&mut to),
            of_type: self.of_type.as_ref().map(&mut to),
            written_by: self.written_by.as_ref().map(&mut to),
        }
    }
}

/// The code of a body.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Inside<T> {
    /// The first is what it gives back.
    #[serde(deserialize_with = "purse::list")]
    pub locals: Vec<Local<T>>,
    /// The first runs first.
    #[serde(deserialize_with = "purse::list")]
    pub blocks: Vec<Block<T>>,
    /// Where the language itself may end the program, in the order of the blocks.
    #[serde(deserialize_with = "purse::list")]
    pub crashes: Vec<Crash<T>>,
}

/// A place at which the language itself ends the program where something does not fit.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Crash<T> {
    /// The block at whose end it stands.
    pub block: usize,
    /// What does not fit there.
    pub by: Misfit,
    /// What decides: the index and the length, the range, the divisor, or what is calculated with.
    #[serde(deserialize_with = "purse::list")]
    pub of: Vec<Value<T>>,
    /// The line, from 1.
    pub line: u32,
}

/// Why the language ends the program.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Misfit {
    /// Nothing lies at an index or a key.
    Index,
    /// A range does not lie within a list or a text, or cuts a letter.
    Slice,
    /// A number is divided by zero.
    Division,
    /// A number is too large for its type. Only a program that is built to look for that ends there.
    Overflow,
}

impl<T> Inside<T> {
    /// Whether each number in it is that of a block or of a local of its own.
    pub(crate) fn holds_all(&self) -> bool {
        let (locals, blocks) = (self.locals.len(), self.blocks.len());
        let holds = |place: &Place<T>| place.local < locals;
        let reads = |values: &[Value<T>]| {
            values.iter().all(|value| match value {
                Value::Place(place) => holds(place),
                Value::Fixed(_)
                | Value::Named(_)
                | Value::Function(_)
                | Value::Untold(_) => true,
            })
        };
        blocks > 0
            && self.blocks.iter().all(|block| {
                let writes = block.writes.iter();
                let ends = match &block.end {
                    End::Call(call) => {
                        reads(&call.args)
                            && reads(call.by.as_slice())
                            && holds(&call.result)
                            && call.next.is_none_or(|next| next < blocks)
                    }
                    End::Switch { on, values, other } => {
                        reads(slice::from_ref(on))
                            && values.iter().all(|(_, next)| *next < blocks)
                            && *other < blocks
                    }
                    End::Drop { of, next, .. } => holds(of) && *next < blocks,
                    End::Go(next) => *next < blocks,
                    End::Return | End::Dead => true,
                };
                ends && writes.clone().all(|one| holds(&one.to) && reads(&one.of))
            })
            && self
                .crashes
                .iter()
                .all(|crash| crash.block < blocks && reads(&crash.of))
    }

    pub(crate) fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> Inside<U> {
        let locals = self.locals.iter().map(|one| Local {
            name: one.name.as_ref().map(&mut *to),
            may_change: one.may_change,
            holds: one.holds,
            lends: one.lends,
            tells: one.tells,
        });
        let locals = locals.collect();
        let crashes = self.crashes.iter().map(|one| Crash {
            block: one.block,
            by: one.by,
            of: one.of.iter().map(|one| one.map(to)).collect(),
            line: one.line,
        });
        let crashes = crashes.collect();
        Inside {
            crashes,
            locals,
            blocks: self.blocks.iter().map(|one| one.map(to)).collect(),
        }
    }
}

/// A variable, or a value on its way.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Local<T> {
    /// A variable's name.
    pub name: Option<T>,
    /// Whether it is a borrow or a pointer through which its value may change.
    pub may_change: bool,
    /// Whether its type may hold a borrow.
    pub holds: bool,
    /// Whether it is a borrow or a pointer through which something may be changed, or its type names one that it holds.
    pub lends: bool,
    /// Whether it tells how something ended: a `Result`, an `Option` or a `bool`, or a future that gives one.
    pub tells: bool,
}

/// Writes that follow one another, and where the code goes then.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Block<T> {
    /// They.
    #[serde(deserialize_with = "purse::list")]
    pub writes: Vec<Write<T>>,
    /// Where it goes.
    pub end: End<T>,
}

impl<T> Block<T> {
    fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> Block<U> {
        Block {
            writes: self.writes.iter().map(|one| one.map(to)).collect(),
            end: self.end.map(to),
        }
    }
}

/// A place that is given something.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Write<T> {
    /// The place.
    pub to: Place<T>,
    /// What is done with the values.
    pub makes: Makes<T>,
    /// The values.
    #[serde(deserialize_with = "purse::list")]
    pub of: Vec<Value<T>>,
    /// The line, from 1.
    pub line: u32,
}

impl<T> Write<T> {
    fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> Write<U> {
        Write {
            to: self.to.map(to),
            makes: self.makes.map(to),
            of: self.of.iter().map(|one| one.map(to)).collect(),
            line: self.line,
        }
    }
}

/// How a block ends.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub enum End<T> {
    /// By a call. It is by far the largest end, and most blocks have another.
    Call(#[serde(deserialize_with = "purse::boxed")] Box<Call<T>>),
    /// By a branch.
    Switch {
        /// What decides.
        on: Value<T>,
        /// Each number with the block that it leads to.
        #[serde(deserialize_with = "purse::list")]
        values: Vec<(T, usize)>,
        /// The block for any other.
        other: usize,
    },
    /// By the end of a value's life.
    Drop {
        /// Where the value lies.
        of: Place<T>,
        /// The functions `Drop::drop` that run there, those of its parts among them; an empty one where its type does not
        /// tell all that it holds, as behind `dyn`.
        #[serde(deserialize_with = "purse::list")]
        runs: Vec<T>,
        /// The block that follows.
        next: usize,
        /// The line, from 1.
        line: u32,
    },
    /// In another block.
    Go(usize),
    /// The body gives back its first local.
    Return,
    /// Nothing follows that a caller sees.
    Dead,
}

impl<T> End<T> {
    fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> End<U> {
        match self {
            Self::Call(call) => End::Call(Box::new(Call {
                to: to(&call.to),
                real: to(&call.real),
                dynamic: call.dynamic,
                args: call.args.iter().map(|one| one.map(to)).collect(),
                given: call.given.iter().map(|one| one.map(to)).collect(),
                made_for: call.made_for.iter().map(|one| one.map(to)).collect(),
                result: call.result.map(to),
                types: call.types.iter().map(&mut *to).collect(),
                run: call.run.clone(),
                hidden: call.hidden.clone(),
                by: call.by.as_ref().map(|by| by.map(to)),
                next: call.next,
                line: call.line,
            })),
            Self::Switch { on, values, other } => End::Switch {
                on: on.map(to),
                values: values.iter().map(|(one, at)| (to(one), *at)).collect(),
                other: *other,
            },
            Self::Drop {
                of,
                runs,
                next,
                line,
            } => End::Drop {
                of: of.map(to),
                runs: runs.iter().map(to).collect(),
                next: *next,
                line: *line,
            },
            Self::Go(next) => End::Go(*next),
            Self::Return => End::Return,
            Self::Dead => End::Dead,
        }
    }
}

/// A call.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Call<T> {
    /// The function that the code names; empty where it runs one that it was handed.
    pub to: T,
    /// The one that runs, where the compiler knows it: of a trait's function that of the type.
    pub real: T,
    /// Whether only the running program knows which one runs.
    pub dynamic: bool,
    /// What it is given.
    #[serde(deserialize_with = "purse::list")]
    pub args: Vec<Value<T>>,
    /// The type of each of these.
    #[serde(deserialize_with = "purse::list")]
    pub given: Vec<TypeOf<T>>,
    /// The types that the function which runs is called for, by the numbers of its parameters; a lifetime and a constant are
    /// not told. Empty for a function of the language, and where none is a type.
    #[serde(deserialize_with = "purse::list")]
    pub made_for: Vec<TypeOf<T>>,
    /// Where its answer goes.
    pub result: Place<T>,
    /// Of a call into another crate, the structs and enums of ours in what it is given, in what it answers and in what it
    /// is called for; an empty one stands for a type that the code does not name, as behind `dyn`.
    #[serde(deserialize_with = "purse::list")]
    pub types: Vec<T>,
    /// The numbers of the arguments, from 0, that whoever has them can run: a closure, a function by its name or by a
    /// pointer, and what is bound by `Fn`, also behind a borrow or a box.
    #[serde(deserialize_with = "purse::list")]
    pub run: Vec<usize>,
    /// The numbers of the arguments, from 0, in which something lies that runs a function which their type does not name: a
    /// function pointer, or a function, an iterator or a future behind `dyn` or a type's parameter.
    #[serde(deserialize_with = "purse::list")]
    pub hidden: Vec<usize>,
    /// What holds the function that runs, where the code names none.
    pub by: Option<Value<T>>,
    /// The block that follows; none where it never comes back.
    pub next: Option<usize>,
    /// The line, from 1.
    pub line: u32,
}

impl<T> Call<T> {
    /// Whether whoever has the argument with this number, from 0, may run something that lies in it.
    pub fn may_run(&self, at: usize) -> bool {
        self.run.contains(&at) || self.hidden.contains(&at)
    }
}

/// The type of a value, references left aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypeOf<T> {
    /// The one with this path, without the types that it is made for; of the language's own ones a word, as `str`, `u32`, `slice`,
    /// `array`, `tuple`, `pointer`, `function`, `closure` or `future`.
    Named(T),
    /// What the function around is called for as its parameter with this number, from 0.
    Parameter(usize),
    /// One behind `dyn`, which only the running program knows.
    Dynamic,
    /// The facts do not tell it.
    Untold,
}

impl<T> TypeOf<T> {
    fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> TypeOf<U> {
        match self {
            Self::Named(path) => TypeOf::Named(to(path)),
            Self::Parameter(at) => TypeOf::Parameter(*at),
            Self::Dynamic => TypeOf::Dynamic,
            Self::Untold => TypeOf::Untold,
        }
    }
}

/// What an assignment does with the values that it is given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Makes<T> {
    /// The value itself, or the same in another type that has room for it.
    Same,
    /// A borrow.
    Borrow,
    /// A struct, or an enum's variant, by its path.
    Made(T),
    /// A closure with what it takes from around it, by the path of its code.
    Closure(T),
    /// Several values side by side.
    Tuple,
    /// The number of the variant that a value of this enum is.
    VariantOf(T),
    /// Whether one value stands so to another, both of which are given.
    Compared {
        /// How.
        test: Test,
        /// Whether one of any two such values is the smaller one or both are the same, which is not so of floats.
        total: bool,
    },
    /// The opposite of a `bool`.
    Not,
    /// A value worked out of those given.
    Computed,
    /// What the compiler's facts do not tell.
    Untold,
}

/// How the first of two values is asked to stand to the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Test {
    /// `<`
    Less,
    /// `<=`
    AtMost,
    /// `>`
    More,
    /// `>=`
    AtLeast,
    /// `==`
    Same,
    /// `!=`
    Other,
}

impl<T> Makes<T> {
    fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> Makes<U> {
        match self {
            Self::Same => Makes::Same,
            Self::Borrow => Makes::Borrow,
            Self::Made(path) => Makes::Made(to(path)),
            Self::Closure(path) => Makes::Closure(to(path)),
            Self::Tuple => Makes::Tuple,
            Self::VariantOf(path) => Makes::VariantOf(to(path)),
            Self::Compared { test, total } => Makes::Compared {
                test: *test,
                total: *total,
            },
            Self::Not => Makes::Not,
            Self::Computed => Makes::Computed,
            Self::Untold => Makes::Untold,
        }
    }
}

/// Something that the code reads.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub enum Value<T> {
    /// What lies in a place.
    Place(Place<T>),
    /// A constant, as the compiler prints it.
    Fixed(T),
    /// A constant or a static with a name, by its path.
    Named(T),
    /// A function as a value.
    Function(T),
    /// What the compiler's facts do not tell, with the functions, constants and statics that it is made of, as far as they
    /// are known: whoever has it may run what those hold.
    Untold(#[serde(deserialize_with = "purse::list")] Vec<T>),
}

impl<T> Value<T> {
    /// The place that it is, where it is one.
    pub fn place(&self) -> Option<&Place<T>> {
        match self {
            Self::Place(place) => Some(place),
            Self::Function(_) | Self::Fixed(_) | Self::Named(_) | Self::Untold(_) => None,
        }
    }

    fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> Value<U> {
        match self {
            Self::Place(place) => Value::Place(place.map(to)),
            Self::Fixed(text) => Value::Fixed(to(text)),
            Self::Named(path) => Value::Named(to(path)),
            Self::Function(path) => Value::Function(to(path)),
            Self::Untold(of) => Value::Untold(of.iter().map(to).collect()),
        }
    }
}

/// A local, or a part of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Place<T> {
    /// The local's number.
    pub local: usize,
    /// The way from it to the part.
    #[serde(deserialize_with = "purse::list")]
    pub steps: Vec<Step<T>>,
}

impl<T: Clone> Place<T> {
    /// What `steps` lead to from a borrow of this place.
    pub fn lending(&self, steps: &[Step<T>]) -> Self {
        let rest = match steps {
            [Step::Behind, rest @ ..] => rest,
            rest => rest,
        };
        Self {
            local: self.local,
            steps: [&self.steps, rest].concat(),
        }
    }
}

impl<T> Place<T> {
    fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> Place<U> {
        let steps = self.steps.iter().map(|one| match one {
            Step::Behind => Step::Behind,
            Step::Variant(name) => Step::Variant(to(name)),
            Step::Field(path) => Step::Field(to(path)),
            Step::Part(at) => Step::Part(*at),
            Step::Element => Step::Element,
        });
        Place {
            local: self.local,
            steps: steps.collect(),
        }
    }

    /// Whether one of the places is a part of the other.
    pub fn meets(&self, other: &Self) -> bool
    where
        T: PartialEq,
    {
        let mut both = self.steps.iter().zip(&other.steps);
        self.local == other.local && both.all(|(one, two)| one == two)
    }

    /// The field that it is, or that it lies in.
    pub fn field(&self) -> Option<&T> {
        self.steps.iter().rev().find_map(|step| match step {
            Step::Field(path) => Some(path),
            Step::Behind | Step::Variant(_) | Step::Part(_) | Step::Element => None,
        })
    }
}

/// A step from a value into a part of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Step<T> {
    /// What the borrow or the pointer points to.
    Behind,
    /// It is this variant.
    Variant(T),
    /// The field with this path: its type, its variant where that is an enum, and its name.
    Field(T),
    /// A part of a tuple, or what a closure took from around it.
    Part(usize),
    /// An element of an array or a slice, or several of them; which one is not told. A write to it leaves the others as they
    /// were.
    Element,
}

/// A file of code in a package's folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Beside<T> {
    /// It, as the compiler is given those of the package.
    pub file: T,
    /// The names in one that the crate does not read and that is not there for tests, measurements or examples alone.
    #[serde(deserialize_with = "purse::list")]
    pub words: Vec<T>,
}

impl<T> Beside<T> {
    pub(crate) fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> Beside<U> {
        Beside {
            file: to(&self.file),
            words: self.words.iter().map(to).collect(),
        }
    }
}

/// The folders of a package that cargo builds for tests, measurements and examples alone.
const APART: [&str; 3] = ["benches", "examples", "tests"];

/// Whether a file, as its package names it, is there for tests, measurements or examples alone.
pub fn stands_apart(below: &Path) -> bool {
    let first = below.components().next();
    first.is_some_and(|first| APART.iter().any(|name| first.as_os_str() == *name))
}

/// What stands in a file and the compiler left out of the crate.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct LeftOut<T> {
    /// The file, as the compiler was given it.
    pub file: T,
    /// Its first line, from 1.
    pub line: u32,
    /// Its last line.
    pub last: u32,
    /// Its name; none of a statement or of an `impl`.
    pub name: Option<T>,
    /// The condition that does not hold, as it is written; none for a macro's call with a condition among its words.
    pub needs: Option<T>,
    /// Whether it is there for tests alone.
    pub test: bool,
    /// The words of the paths, the fields, the method calls and the macros' calls in it.
    #[serde(deserialize_with = "purse::list")]
    pub words: Vec<T>,
    /// For a module in files of its own their path, without the `.rs` or the `/` behind it.
    pub module: Option<T>,
}

impl<T> LeftOut<T> {
    pub(crate) fn map<U>(&self, to: &mut impl FnMut(&T) -> U) -> LeftOut<U> {
        LeftOut {
            file: to(&self.file),
            line: self.line,
            last: self.last,
            name: self.name.as_ref().map(&mut *to),
            needs: self.needs.as_ref().map(&mut *to),
            test: self.test,
            words: self.words.iter().map(&mut *to).collect(),
            module: self.module.as_ref().map(to),
        }
    }
}
