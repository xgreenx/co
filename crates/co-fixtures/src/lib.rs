//! Test drivers the co crates' suites share: a temporary task store, a fake GitHub, a program at a path, a transcript's
//! lines and the warnings a test logs.

#![deny(dead_code)]
#![deny(missing_docs)]

#[cfg(feature = "test-helpers")]
mod alike;
#[cfg(feature = "test-helpers")]
mod any_system;
#[cfg(feature = "test-helpers")]
pub mod carry;
#[cfg(feature = "test-helpers")]
pub mod clock;
#[cfg(feature = "test-helpers")]
pub mod cost;
#[cfg(feature = "test-helpers")]
pub mod crowded;
#[cfg(feature = "test-helpers")]
pub mod daemon;
#[cfg(feature = "test-helpers")]
mod exits;
#[cfg(feature = "test-helpers")]
pub mod github;
#[cfg(feature = "test-helpers")]
mod helper;
#[cfg(feature = "test-helpers")]
pub mod knowledge;
#[cfg(feature = "test-helpers")]
mod level;
#[cfg(feature = "test-helpers")]
pub mod logs;
#[cfg(feature = "test-helpers")]
pub mod movers;
#[cfg(feature = "test-helpers")]
mod names;
#[cfg(feature = "test-helpers")]
pub mod orders;
#[cfg(feature = "test-helpers")]
mod prepared;
#[cfg(feature = "test-helpers")]
mod program;
#[cfg(feature = "test-helpers")]
pub mod renamed;
#[cfg(feature = "test-helpers")]
pub mod roles;
#[cfg(feature = "test-helpers")]
pub mod settings;
pub mod staff;
#[cfg(feature = "test-helpers")]
pub mod store;
#[cfg(feature = "test-helpers")]
mod suite;
#[cfg(feature = "test-helpers")]
pub mod tasks;
#[cfg(feature = "test-helpers")]
pub mod transcript;

#[cfg(feature = "test-helpers")]
pub use alike::written_out;
#[cfg(feature = "test-helpers")]
pub use any_system::AnySystem;
#[cfg(feature = "test-helpers")]
pub use exits::ExitsWithin;
#[cfg(feature = "test-helpers")]
pub use helper::Helper;
#[cfg(feature = "test-helpers")]
pub use level::{
    TELLS_LEVEL,
    level_behind,
};
#[cfg(feature = "test-helpers")]
pub use names::{
    company_session,
    member_name,
};
#[cfg(feature = "test-helpers")]
pub use prepared::{
    Folder,
    Prepared,
};
#[cfg(feature = "test-helpers")]
pub use program::Program;
#[cfg(feature = "test-helpers")]
pub use suite::Suite;
