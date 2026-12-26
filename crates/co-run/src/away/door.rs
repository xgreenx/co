//! The way of a call to the other machine through a program that may make it: a run's own process starts no ssh where
//! macOS's lock holds its member. Both sides of the connection speak in pieces, each behind its length; an empty one ends
//! a side, with an exit code behind it.

use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use co_core::{Exited, Whole as _};

/// What a caller says first: that it hands in a job.
pub const JOB: &[u8; 4] = b"job\n";

/// The longest piece.
const PIECE: usize = 64 * 1024;

/// Writes one side of the connection.
pub(crate) struct Pieces<W>(pub W);

impl<W: Write> Pieces<W> {
    /// Ends the side, with `code` for how it ended.
    pub(crate) fn end(mut self, code: i32) -> io::Result<()> {
        self.0.write_all(&0_u32.to_be_bytes())?;
        self.0.write_all(&code.to_be_bytes())?;
        self.0.flush()
    }
}

impl<W: Write> Write for Pieces<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let piece = &bytes[..bytes.len().min(PIECE)];
        let Some(length) = u32::try_from(piece.len()).ok().filter(|length| *length > 0) else {
            return Ok(0);
        };
        self.0.write_all(&length.to_be_bytes())?;
        self.0.write_all(piece)?;
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// Reads one side of the connection, to its end.
pub(crate) struct Side<R> {
    from: R,
    left: usize,
    /// The code behind the side's end, once read.
    ended: Arc<Mutex<Option<i32>>>,
}

impl<R: Read> Side<R> {
    pub(crate) fn of(from: R) -> Side<R> {
        Side {
            from,
            left: 0,
            ended: Arc::default(),
        }
    }

    /// Where the code will stand.
    pub(crate) fn code(&self) -> Arc<Mutex<Option<i32>>> {
        Arc::clone(&self.ended)
    }

    fn number(&mut self) -> io::Result<[u8; 4]> {
        let mut number = [0; 4];
        self.from.read_exact(&mut number)?;
        Ok(number)
    }
}

impl<R: Read> Read for Side<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.ended.lock().whole().is_some() || into.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            self.left = usize::try_from(u32::from_be_bytes(self.number()?)).map_err(io::Error::other)?;
            if self.left == 0 {
                let code = i32::from_be_bytes(self.number()?);
                *self.ended.lock().whole() = Some(code);
                return Ok(0);
            }
        }
        let room = into.len().min(self.left);
        let read = self.from.read(&mut into[..room])?;
        if read == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.left -= read;
        Ok(read)
    }
}

/// Makes `call` for the process at the other end of `caller`: its side goes to the call's input, the call's output and
/// exit code go back. The call ends with the caller.
pub(crate) fn relay(call: &mut Command, caller: &UnixStream) -> io::Result<()> {
    let mut child = call
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let (Some(mut input), Some(mut output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(io::Error::other("the call has no input or output"));
    };
    let child = Arc::new(Mutex::new(child));
    let ends = Arc::clone(&child);
    let mut hears = caller.try_clone()?;
    thread::spawn(move || {
        // A call that ended takes no more; what the caller still sends is read all the same, up to its end.
        let mut side = Side::of(&mut hears);
        if io::copy(&mut side, &mut input).is_err() {
            let _ = io::copy(&mut side, &mut io::sink());
        }
        drop(input);
        // The caller says nothing after its side: whatever comes now, it is gone.
        let _ = hears.read(&mut [0]);
        // One that ended already is no fault.
        let _ = ends.lock().whole().kill();
    });
    let mut says = Pieces(caller);
    let told = io::copy(&mut output, &mut says);
    if told.is_err() {
        // Nobody reads on, so the call stands before its full pipe.
        child.lock().whole().kill()?;
    }
    // The wait goes without the lock, which the thread above needs to end the call.
    let exited = Exited::watch(&child.lock().whole());
    if let Ok(ended) = exited.within(Duration::MAX) {
        ended?;
    }
    let status = child.lock().whole().wait()?;
    told?;
    says.end(status.code().unwrap_or(-1))?;
    caller.shutdown(Shutdown::Write)
}
