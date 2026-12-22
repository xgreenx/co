//! Whether a command's output reaches the session that ran it.

use std::fs::File;
use std::io::{IsTerminal as _, Stdout};
use std::os::fd::AsFd as _;
use std::os::unix::fs::FileTypeExt as _;

/// Whether what a stream carries may not reach the caller.
pub(crate) trait Filtered {
    /// Whether it runs into a pipe, a filter's input, or a device that is no terminal, such as `/dev/null`. Claude Code
    /// reads a command's output from a file. False where the system does not say.
    fn filtered(&self) -> bool;
}

impl Filtered for Stdout {
    fn filtered(&self) -> bool {
        let kind = self
            .as_fd()
            .try_clone_to_owned()
            .and_then(|fd| File::from(fd).metadata())
            .map(|meta| meta.file_type());
        kind.is_ok_and(|kind| kind.is_fifo() || kind.is_char_device() && !self.is_terminal())
    }
}
