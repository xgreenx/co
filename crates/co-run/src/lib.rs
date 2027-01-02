//! One queue for the builds and tests of a machine. A run is a process of its own and a file in one folder, which that
//! process alone writes: no program decides over the queue. A run whose lock is free has ended, however it ended.
#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod anew;
mod away;
mod bare;
mod begun;
mod builds;
mod cache;
mod copies;
mod each;
mod entry;
mod first;
mod folders;
mod in_turn;
mod kept;
mod lanes;
mod left;
mod lent;
mod line;
mod mends;
mod package;
mod parts;
mod picked;
mod pinned;
mod programs;
mod push;
mod quiet;
mod reader;
mod release;
mod report;
mod room;
mod runners;
mod runs;
mod server;
mod silent;
mod standing;
mod tree;
mod turn;

pub use away::{
    AtDoor,
    Away,
    Branches,
    CODE,
    Calls,
    Carries,
    Ended,
    GITHUB,
    Goes,
    Heads,
    Held,
    Host,
    Hosted,
    Install,
    Job,
    Leaves,
    Look,
    Machine,
    Made,
    Name,
    NoName,
    NoPattern,
    Offers,
    Pack,
    Part,
    Pattern,
    Reach,
    Readers,
    Reads,
    Relayed,
    RepositoryRow,
    Rows,
    RunFolder,
    RunFolderError,
    Search,
    Sends,
    Stays,
    Tests,
    Wanted,
    Whole,
};
pub use bare::{
    BareCopy,
    BareError,
};
pub use begun::Begun;
pub use builds::PastBuilds;
pub use cache::{
    CachePort,
    Listener,
    SlowServer,
};
pub use copies::{
    Copies,
    CopyError,
    LeftOut,
};
pub use each::{
    Each,
    Ending,
    Mark,
};
pub use entry::{
    Adder,
    End,
    Entry,
    Limit,
    OURS,
    Out,
    Shut,
    State,
    What,
};
pub use first::Programs;
pub use folders::{
    NoFolder,
    ProgramFolders,
};
pub use in_turn::{
    Heard,
    InTurn,
};
pub use kept::{
    Kept,
    KeptError,
    KeptPrograms,
    LayRoute,
    NoToolchain,
    RUSTUP,
    SessionsCargo,
    Toolchain,
    WithoutToolchain,
};
pub use lanes::{
    Asked,
    Ci,
    Front,
    Lane,
    Lanes,
    NamedTests,
    Places,
    ProgramName,
    ProgramRun,
    RECORDER,
    Renewal,
    Source,
    Start,
    Started,
    WholeRun,
};
pub use left::KeptBuild;
pub use lent::{
    LentError,
    LentRepo,
};
pub use line::Line;
pub use mends::{
    Mended,
    Mends,
};
pub use parts::Parts;
pub use picked::{
    BuiltTests,
    Digests,
    Lister,
    NamesBeside,
    NoDigests,
    NoLister,
    PickedTests,
};
pub use pinned::{
    Lacking,
    OtherRust,
    Pinned,
};
pub use push::{
    Cleared,
    JoinedInto,
    OfPush,
    OnlyWhile,
    Silence,
    Target,
    Unsent,
};
pub use quiet::Quiet;
pub use reader::{
    Reader,
    Reading,
};
pub use release::{
    NoProgramRelease,
    ProgramRelease,
};
pub use report::{
    Report,
    Tested,
};
pub use room::RoomError;
pub use runners::Runners;
pub use runs::{
    GRACE,
    HostedEnd,
    Looked,
    Over,
    Place,
    Queued,
    Runs,
    RunsError,
    Seen,
    Standing,
    USUAL_BACK,
};
pub use server::{
    Server,
    ServerError,
};
pub use tree::{
    Files,
    NoCopy,
    TreeError,
};
pub use turn::{
    Follow,
    Said,
    SaysClippy,
    Starts,
    Stop,
    Turn,
    TurnError,
};
