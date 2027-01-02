//! What has no part in the making of an index: it reads a finished one, keeps it or tells of it, or it builds and tries a
//! version of this program. The digest that names what makes an index leaves this folder out, and without the feature `apart`
//! the rest compiles alone: what an index is made by stands outside.

mod alone;
mod by_name;
mod change;
mod descent;
mod graph;
mod making;
mod needs;
mod own_tests;
mod reaches;
mod sent;
mod shelf;
mod suites;
mod traces;
mod uses;
mod walk;

pub use alone::Alone;
pub use by_name::{
    Around,
    CompiledLines,
    Listed,
    Meant,
    NearTests,
    Nearest,
    OnLines,
    Written,
};
pub use change::{
    Change,
    Hunk,
    Hunks,
};
pub use descent::{
    NoDescent,
    Starts,
};
pub use making::{
    MakeError,
    Making,
};
pub use own_tests::{
    FoundTests,
    OwnTests,
    OwnTestsError,
};
pub use reaches::{
    Answer,
    Asked,
    Caller,
    Changed,
    Entries,
    Entry,
    EntryTraces,
    Named,
    Namer,
    Reaches,
    Step,
    Trace,
    Upward,
    WIDE,
    Way,
};
pub use sent::{
    Sent,
    SentError,
};
pub use shelf::{
    Brought,
    CodeShelves,
    LastRecord,
    Look,
    Loss,
    NO_BASE,
    Recorded,
    ReviewedHeads,
    Shelf,
    ShelfError,
    TRIES,
    TraceShelf,
    Unseen,
    WithCode,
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
pub use traces::{
    COUNTED,
    Count,
    Each,
    Pick,
    Traces,
};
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
