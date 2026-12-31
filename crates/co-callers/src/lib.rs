//! Who calls a function: the ways from a changed name up to the command, hook, duty, route or button that a person or a
//! program uses.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod alone;
mod answered;
mod arguments;
mod build;
mod by_name;
mod cases;
mod change;
mod checkout;
mod commands;
mod compiled;
mod contracts;
mod copy;
mod counted;
mod descent;
mod doors;
mod facts;
mod fence;
mod fenced;
mod graph;
mod index;
mod known;
mod last_build;
mod libraries;
mod lines;
mod links;
mod lints;
mod loaded;
mod making;
mod manifests;
mod missing;
mod names;
mod needs;
mod opened;
mod own_tests;
mod page;
mod parts;
mod picks;
mod ran;
mod reaches;
mod read_by;
mod reader;
mod remarks;
mod rules;
mod scip;
mod script;
mod sent;
mod shelf;
mod submodules;
mod suites;
mod symbol;
mod testcode;
mod tests;
mod texts;
mod toolchain;
mod traces;
mod typescript;
mod uses;
mod walk;
mod workspaces;

pub use alone::Alone;
pub use answered::{
    Answered,
    MOST_PACKED,
    NotRead,
    Question,
};
pub use build::BuildError;
pub use by_name::{
    Around,
    Listed,
    Meant,
    NearTests,
    OnLines,
};
pub use co_facts::Find;
pub use compiled::{
    Build,
    CompileError,
    Compiled,
    Whose,
};
pub use contracts::Switched;
pub use descent::{
    NoDescent,
    Starts,
};
pub use fence::{
    Bounds,
    FenceError,
    LeftIn,
    STOP,
};
pub use fenced::FencedError;
pub use index::{
    Cut,
    Index,
    MAKER,
    What,
};
pub use last_build::LastBuild;
pub use lints::{
    IN_LOOP,
    NOT_KNOWN,
    STORED,
    Touched,
};
pub use making::{
    MakeError,
    Making,
};
pub use missing::Language;
pub use names::NameKind;
pub use opened::{
    Lent,
    NoFolder,
    Opened,
    Started,
};
pub use own_tests::{
    FoundTests,
    OwnTests,
    OwnTestsError,
};
pub use ran::{
    RECORD,
    RanFunction,
    Record,
};
pub use reaches::{
    Answer,
    Asked,
    Caller,
    Changed,
    Entries,
    Entry,
    EntryTraces,
    Kind,
    Named,
    Namer,
    Place,
    Reaches,
    Source,
    Step,
    Trace,
    Upward,
    WIDE,
    Way,
};
pub use read_by::{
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
pub use sent::{
    Sent,
    SentError,
};
pub use shelf::{
    Brought,
    LastRecord,
    Look,
    NO_BASE,
    NoIndex,
    Note,
    Reading,
    Recorded,
    ReviewedHeads,
    Shelf,
    ShelfError,
    TRIES,
    TraceShelf,
    Unseen,
    Why,
};
pub use suites::{
    Laid,
    Outside,
    Program,
    Results,
    Suite,
    SuiteError,
    Suites,
};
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
pub use traces::{
    COUNTED,
    Count,
    Each,
    Pick,
    Traces,
};
pub use typescript::ScriptPrograms;
pub use uses::{
    Beside,
    FileNames,
    Found,
    Read,
    TooManyNames,
    Use,
    Used,
    Uses,
};
pub use workspaces::NoWorkspace;
