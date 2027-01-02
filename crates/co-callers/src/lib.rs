//! Who calls a function: the ways from a changed name up to the command, hook, duty, route or button that a person or a
//! program uses.

// What `apart` alone uses is dead without it.
#![cfg_attr(feature = "apart", deny(dead_code))]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod answered;
#[cfg(feature = "apart")]
mod apart;
mod arguments;
mod build;
mod cases;
mod checkout;
mod commands;
mod compiled;
mod contracts;
mod copy;
mod counted;
mod doors;
mod facts;
mod fence;
mod fenced;
mod flows;
mod index;
mod known;
mod last_build;
mod libraries;
mod lines;
mod links;
mod lints;
mod loaded;
mod manifests;
mod missing;
mod names;
mod note;
mod opened;
mod page;
mod parts;
mod picks;
mod ran;
mod read_by;
mod reader;
mod remarks;
mod rules;
mod scip;
mod script;
mod submodules;
mod symbol;
mod testcode;
mod tests;
mod texts;
mod toolchain;
mod typescript;
mod workspaces;

pub use answered::{
    Answered,
    MOST_PACKED,
    NotRead,
    Question,
};
#[cfg(feature = "apart")]
pub use apart::*;
pub use build::BuildError;
pub use co_facts::Find;
pub use compiled::{
    Build,
    CompileError,
    Compiled,
    Whose,
};
pub use contracts::Switched;
pub use fence::{
    Bounds,
    FenceError,
    LeftIn,
    STOP,
};
pub use fenced::FencedError;
pub use flows::{
    CommitCode,
    NoCode,
};
pub use index::{
    Cut,
    Index,
    Kind,
    MAKER,
    PartKind,
    Place,
    Source,
    TypePart,
    What,
};
pub use last_build::LastBuild;
pub use lints::{
    IN_LOOP,
    NOT_KNOWN,
    STORED,
    Touched,
};
pub use missing::Language;
pub use names::NameKind;
pub use note::{
    Conditions,
    Lost,
    NoIndex,
    Note,
    Reading,
    Why,
};
pub use opened::{
    Lent,
    NoFolder,
    Opened,
    Started,
};
pub use parts::RustItems;
pub use ran::{
    RECORD,
    RanFunction,
    Record,
};
pub use read_by::{
    CompiledFor,
    Feature,
    Limits,
    NoFeature,
    ReadBy,
    USUAL,
};
pub use reader::{
    NoPart,
    Reader,
    Readers,
};
pub use remarks::Remarks;
pub use scip::NotScip;
pub use script::is_script;
pub use tests::{
    Affected,
    NoList,
    Picked,
    Test,
};
pub use texts::{
    Files,
    MOST_TEXT,
};
pub use toolchain::{
    CLIPPY,
    Compiler,
    TESTED_CLIPPY,
    hand_over,
};
pub use typescript::ScriptPrograms;
pub use workspaces::NoWorkspace;
