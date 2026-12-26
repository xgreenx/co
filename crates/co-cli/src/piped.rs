//! The program's standard output, and whether somebody still reads it.

use std::io::{self, ErrorKind, Stdout, Write};

use co_core::Refusal;

/// Standard output. A reader that has what it wants, as `head` does, closes it before all is written.
pub(crate) struct Piped {
    to: Stdout,
    closed: bool,
}

impl Piped {
    /// How a [`Refusal`] begins that says that the output was not written.
    pub(crate) const UNWRITTEN: &str = "cannot write the output: ";

    /// The standard output of this process.
    pub(crate) fn stdout() -> Piped {
        Piped {
            to: io::stdout(),
            closed: false,
        }
    }

    /// Whether `refusal` says only that its reader closed the output, which that one knows.
    pub(crate) fn ended_by(&self, refusal: &Refusal) -> bool {
        self.closed && refusal.reason().starts_with(Piped::UNWRITTEN)
    }

    fn seen<T>(&mut self, written: io::Result<T>) -> io::Result<T> {
        self.closed |= written
            .as_ref()
            .is_err_and(|error| error.kind() == ErrorKind::BrokenPipe);
        written
    }
}

impl Write for Piped {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.to.write(bytes);
        self.seen(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        let flushed = self.to.flush();
        self.seen(flushed)
    }
}
