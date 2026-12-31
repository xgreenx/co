//! `co` run as a program, and a home to run it under.

use std::{
    io::{
        self,
        ErrorKind,
        Write,
    },
    process::{
        Command,
        Output,
        Stdio,
    },
};

use tempfile::TempDir;

/// A folder short enough for a daemon's socket under it.
pub(crate) fn short_home() -> TempDir {
    tempfile::Builder::new()
        .prefix("co")
        .tempdir_in("/tmp")
        .expect("a short home")
}

/// An output whose reader is gone.
pub(crate) struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// How a run of `co` ended.
pub(crate) struct Ran {
    pub(crate) code: Option<i32>,
    pub(crate) out: String,
    pub(crate) err: String,
}

impl Ran {
    /// The run of `command`.
    pub(crate) fn of(command: &mut Command) -> Ran {
        command.output().expect("co runs").into()
    }

    /// The run of `command` with `input` on its standard input.
    pub(crate) fn given(command: &mut Command, input: &str) -> Ran {
        let piped = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = piped.spawn().expect("co starts");
        let mut stdin = child.stdin.take().expect("its input");
        match stdin.write_all(input.as_bytes()) {
            // It ended before it read all, as one that refuses its words does. How it ended tells the rest.
            Err(error) if error.kind() == ErrorKind::BrokenPipe => {}
            written => written.expect("the input is written"),
        }
        drop(stdin);
        child.wait_with_output().expect("co ends").into()
    }
}

impl From<Output> for Ran {
    fn from(ran: Output) -> Ran {
        Ran {
            code: ran.status.code(),
            out: String::from_utf8(ran.stdout).expect("text"),
            err: String::from_utf8(ran.stderr).expect("text"),
        }
    }
}

/// Break: take it for a fault that a program ends before it read its input, and each test of a refusal with one fails now and
/// then.
#[test]
fn a_run_that_reads_no_input_is_told_by_its_end() {
    // More than a pipe holds.
    let ran = Ran::given(&mut Command::new("false"), &"x".repeat(1 << 20));
    assert_eq!(ran.code, Some(1));
}
