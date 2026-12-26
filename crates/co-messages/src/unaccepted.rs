//! What a listener does after an accept that failed.

use std::{
    io,
    thread,
    time::Duration,
};

use nix::errno::Errno;

/// Why an accept failed, which decides whether the listener goes on.
#[derive(Debug, PartialEq, Eq)]
pub enum Unaccepted {
    /// That one connection's: it was aborted, or the call was interrupted.
    One,
    /// The process or the system is out of descriptors or buffers until some close.
    ForNow,
    /// The listener's own.
    Listener,
}

impl Unaccepted {
    /// How long a listener waits before it accepts again after [`Unaccepted::ForNow`]: no event tells a process that a
    /// descriptor came free. On Linux the listener stays readable meanwhile, so an accept at once would only fail
    /// again; macOS drops the connection.
    const WAIT: Duration = Duration::from_millis(100);

    /// Returns once the next accept may succeed; the listener's own error comes back.
    pub fn outlast(error: io::Error) -> io::Result<()> {
        match Unaccepted::of(&error) {
            Unaccepted::One => {}
            Unaccepted::ForNow => {
                tracing::warn!(%error, "no connection accepted for now, trying again");
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the kernel names no moment when it takes connections again"
                )]
                thread::sleep(Unaccepted::WAIT);
            }
            Unaccepted::Listener => return Err(error),
        }
        Ok(())
    }

    /// What `error` says of the listener.
    pub(crate) fn of(error: &io::Error) -> Unaccepted {
        match error.kind() {
            io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted => {
                return Unaccepted::One
            }
            io::ErrorKind::OutOfMemory => return Unaccepted::ForNow,
            _ => {}
        }
        match error.raw_os_error().map(Errno::from_raw) {
            Some(Errno::EMFILE | Errno::ENFILE | Errno::ENOBUFS | Errno::ENOMEM) => {
                Unaccepted::ForNow
            }
            _ => Unaccepted::Listener,
        }
    }
}
