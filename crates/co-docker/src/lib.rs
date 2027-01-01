//! The virtual machine that Docker runs in: who holds it and until when, and the calls that start and stop it.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod containers;
mod disk;
mod holds;
mod kernel;
mod leftovers;
mod machine;
mod routes;
mod rules;
mod words;

pub use containers::{
    Container,
    Docker,
    DockerError,
};
pub use disk::{
    GaveBack,
    Kept,
    NoImage,
    NoSize,
    Size,
    Space,
    TRIMMER,
    TrimError,
    UNHURRIED,
};
pub use holds::{
    Due,
    Hold,
    HoldError,
    Holder,
    Holds,
};
pub use kernel::KernelSeen;
pub use leftovers::{
    ContainerId,
    Label,
    Labels,
    Leftover,
    Leftovers,
    LeftoversError,
    NoContainerId,
};
pub use machine::{
    Machine,
    MachineError,
};
pub use routes::{
    AskExtend,
    AskHold,
    Because,
    DoneRoute,
    ExtendRoute,
    Given,
    Held,
    HoldRoute,
    LookRoute,
    NoReason,
    NotHeld,
    OwnersMachine,
    Power,
    Stands,
    Wish,
};
pub use rules::{
    DockerRules,
    Mount,
    MountError,
    MountPath,
};
pub use words::{
    DockerWords,
    Ground,
    NotForDocker,
    RunOptions,
    Starter,
};
