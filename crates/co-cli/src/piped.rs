//! A command's output, whose reader may leave before all is written.

use std::io::{
    self,
    ErrorKind,
    Write,
};

/// Where a command prints.
pub trait Output: Write {
    /// Whether its reader left, so that nobody saw the end of what was printed.
    fn left(&self) -> bool {
        false
    }
}

impl Output for Vec<u8> {}

/// An output that takes what comes after its reader left, as `head` does once it has what it wants, so that the command
/// still does all of its work.
pub struct Piped<W> {
    to: W,
    left: bool,
}

impl<W: Write> Piped<W> {
    /// That of `to`.
    pub fn new(to: W) -> Piped<W> {
        Piped { to, left: false }
    }

    /// What `write` gives; `taken` once the reader left.
    fn unless_left<T>(
        &mut self,
        taken: T,
        write: impl FnOnce(&mut W) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.left {
            return Ok(taken);
        }
        match write(&mut self.to) {
            Err(error) if error.kind() == ErrorKind::BrokenPipe => {
                self.left = true;
                Ok(taken)
            }
            written => written,
        }
    }
}

impl<W: Write> Write for Piped<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.unless_left(bytes.len(), |to| to.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.unless_left((), Write::flush)
    }
}

impl<W: Write> Output for Piped<W> {
    fn left(&self) -> bool {
        self.left
    }
}
