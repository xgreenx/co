//! What can go from a machine's disk because it can be built or fetched again, and what stays and why. Only what the
//! settings name may go.
#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod builds;
mod clone;
mod finished;
mod images;
mod lent;
mod log;
mod look;
mod rules;
mod run;
mod unpressed;
mod users;

pub use finished::{
    Answers,
    Asks,
    Checkouts,
    Ends,
    EndsFolders,
    Finished,
    FinishedRules,
    GIVEN_UP,
    REASON,
    Round,
    Work,
};
pub use log::{
    Gone,
    Kept,
    Ran,
    RunLog,
};
pub use look::{
    Disk,
    Kind,
    KindName,
    Look,
    Stay,
    Thing,
};
pub use rules::{
    Cache,
    DiskRules,
    KeepError,
};
pub use run::Run;
pub use unpressed::{
    ByItself,
    CameTo,
    Closes,
    FreesItself,
    IsClosed,
    Unpressed,
};
pub use users::{
    Container,
    Open,
    Users,
    UsersError,
};
