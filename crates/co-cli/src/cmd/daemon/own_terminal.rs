//! Whether a person asks: what the daemon takes from a program that somebody started in a terminal, and from no member.

use co_core::{
    Pid,
    ProcessStart,
    daemon::Caller,
};
use co_store::roster::Callers;
use co_sys::Process;
use thiserror::Error;

/// A program that runs outside every member's session and every sandbox. Where the company locks its members, no member's
/// program is one; without the lock, one that left its session behind looks like it.
pub(crate) struct OwnTerminal(pub(crate) ProcessStart);

/// Why a program is no person's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub(crate) enum NotOwn {
    /// It ended, or another process has its number.
    #[error("the asking process ended")]
    Ended,
    /// It runs in a member's session.
    #[error("a member's session runs this program")]
    Member,
    /// It tells a member's program that left its parents behind.
    #[error("a sandbox of macOS holds this program, as the lock does a member's")]
    Sandboxed,
}

impl OwnTerminal {
    /// That of `caller`, whose session `callers` would know.
    pub(crate) fn of(caller: &Caller, callers: &Callers) -> Result<OwnTerminal, NotOwn> {
        let chain = Pid(caller.pid).ancestors();
        let sandboxed = Process(caller.pid).sandboxed();
        // Looked at last: a pid that another process took since the connect holds another version.
        let same = Process(caller.pid).version() == Some(caller.pid_version);
        let program = chain.first().filter(|_| same).ok_or(NotOwn::Ended)?;
        if callers.session(&chain).is_some() {
            return Err(NotOwn::Member);
        }
        if sandboxed {
            return Err(NotOwn::Sandboxed);
        }
        Ok(OwnTerminal(program.start()))
    }
}
