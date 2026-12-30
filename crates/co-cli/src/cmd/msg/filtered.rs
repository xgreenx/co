//! Whether a command's output reaches the session that ran it.

use std::{
    fs::File,
    io::{
        IsTerminal,
        Stderr,
        Stdout,
    },
    os::{
        fd::AsFd,
        unix::fs::FileTypeExt as _,
    },
};

/// Whether what a stream carries may not reach the caller.
pub(crate) trait Filtered {
    /// Whether it runs into a pipe, a filter's input, or a device that is no terminal, such as `/dev/null`. Claude Code
    /// reads a command's output from a file. False where the system does not say.
    fn filtered(&self) -> bool;
}

/// A stream of this process.
trait Stream: AsFd + IsTerminal {}

impl Stream for Stdout {}
impl Stream for Stderr {}

impl<S: Stream> Filtered for S {
    fn filtered(&self) -> bool {
        let kind = self
            .as_fd()
            .try_clone_to_owned()
            .and_then(|fd| File::from(fd).metadata())
            .map(|meta| meta.file_type());
        kind.is_ok_and(|kind| {
            kind.is_fifo() || kind.is_char_device() && !self.is_terminal()
        })
    }
}
