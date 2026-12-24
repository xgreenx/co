//! What a listener does after an accept that failed.

use std::io;
use std::thread;
use std::time::Duration;

use nix::errno::Errno;

/// Why an accept failed, which decides whether the listener goes on.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// That one connection's: it was aborted, or the call was interrupted.
    One,
    /// The process or the system is out of descriptors or buffers until some close.
    ForNow,
    /// The listener's own.
    Listener,
}

impl Refused {
    /// How long a listener waits before it accepts again after [`Refused::ForNow`]: no event tells a process that a
    /// descriptor came free. On Linux the listener stays readable meanwhile, so an accept at once would only fail
    /// again; macOS drops the connection.
    const WAIT: Duration = Duration::from_millis(100);

    /// Returns once the next accept may succeed; the listener's own error comes back.
    pub fn outlast(error: io::Error) -> io::Result<()> {
        match Refused::of(&error) {
            Refused::One => {}
            Refused::ForNow => {
                tracing::warn!(%error, "no connection accepted for now, trying again");
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the kernel names no moment when it takes connections again"
                )]
                thread::sleep(Refused::WAIT);
            }
            Refused::Listener => return Err(error),
        }
        Ok(())
    }

    fn of(error: &io::Error) -> Refused {
        match error.kind() {
            io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted => return Refused::One,
            io::ErrorKind::OutOfMemory => return Refused::ForNow,
            _ => {}
        }
        match error.raw_os_error().map(Errno::from_raw) {
            Some(Errno::EMFILE | Errno::ENFILE | Errno::ENOBUFS | Errno::ENOMEM) => Refused::ForNow,
            _ => Refused::Listener,
        }
    }
}
