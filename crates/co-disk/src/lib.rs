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
mod docker;
mod images;
mod log;
mod look;
mod run;
mod size;
mod users;

pub use docker::{DockerDisk, GaveBack, TrimError};
pub use log::{Gone, Kept, Ran, RunLog};
pub use look::{Disk, Kind, KindName, Look, Stay, Thing};
pub use run::Run;
pub use users::{Open, Users, UsersError};
