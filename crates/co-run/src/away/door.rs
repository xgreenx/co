//! The way of a call to the other machine through a program that may make it: a run's own process starts no ssh where
//! macOS's lock holds its member. Both sides of the connection speak in pieces, each behind its length; an empty one ends
//! a side, with an exit code behind it.

use std::{
    io::{
        self,
        ErrorKind,
        Read,
        Write,
    },
    net::Shutdown,
    os::unix::net::UnixStream,
    process::{
        Command,
        Stdio,
    },
    sync::{
        Arc,
        Mutex,
    },
    thread,
    time::Duration,
};

use co_core::{
    Exited,
    Sha,
    StartsAlone as _,
    Whole as _,
};

use super::Stays;

/// The words by which a caller begins, one for each of [`AtDoor`].
const RUNS: [u8; 4] = *b"run\n";
const INSTALLS: [u8; 4] = *b"has\n";
/// The digits of a commit.
const COMMIT: usize = 40;

/// What a caller at the door asks for first: a word, and behind it the commit that its own program is built from, since both
/// sides of a job have to speak alike.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtDoor {
    /// A call to the program there, for a job.
    Runs(Sha),
    /// That the program is brought there. The answer is one side: nothing where it stands there now, else why it does not.
    Installs(Sha),
}

impl AtDoor {
    /// The one that comes by `from`; none for other words.
    pub fn read(from: &mut impl Read) -> io::Result<Option<AtDoor>> {
        let (mut word, mut commit) = ([0; RUNS.len()], [0; COMMIT]);
        from.read_exact(&mut word)?;
        let asked = match word {
            RUNS => AtDoor::Runs,
            INSTALLS => AtDoor::Installs,
            _ => return Ok(None),
        };
        from.read_exact(&mut commit)?;
        let commit = str::from_utf8(&commit).ok();
        let commit = commit.and_then(|commit| commit.parse().ok());
        Ok(commit.map(asked))
    }

    /// Says it to whoever listens at `to`.
    pub(crate) fn goes_to(&self, to: &mut impl Write) -> io::Result<()> {
        let (word, commit) = match self {
            AtDoor::Runs(commit) => (RUNS, commit),
            AtDoor::Installs(commit) => (INSTALLS, commit),
        };
        to.write_all(&word)?;
        to.write_all(commit.as_str().as_bytes())
    }

    /// Answers [`AtDoor::Installs`] to the caller at `to`.
    pub fn installed(to: impl Write, came: Result<(), Stays>) -> io::Result<()> {
        let mut side = Pieces(to);
        match came {
            Ok(()) => side.end(0),
            Err(why) => {
                side.write_all(why.to_string().as_bytes())?;
                side.end(1)
            }
        }
    }
}

/// How a caller's side ends where the other machine refused the sign-in: no exit code of a program.
pub(crate) const REFUSED: i32 = -2;
/// The exit code of ssh for each end that is not its command's.
const SSH: i32 = 255;
/// What ssh says of a key that the machine refuses, and of a machine that is not the one of the host key.
const REFUSALS: [&str; 2] = ["Permission denied (", "Host key verification failed"];
/// How much of what the call says beside its output is kept.
const SAID: u64 = 4096;

/// What a call came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relayed {
    /// The machine answered.
    Answered,
    /// It refused the sign-in.
    Refused,
    /// It was closed or did not answer.
    Closed,
}

impl Relayed {
    /// The exit code by which `co run call` tells its daemon of it.
    pub fn code(self) -> u8 {
        match self {
            Relayed::Answered => 0,
            Relayed::Refused => 20,
            Relayed::Closed => 21,
        }
    }

    /// Of a call that ended with `code`, `answered` or not, and says `beside` its output what ssh says. That is read only of
    /// a machine that said nothing, since a job's own errors come the same way.
    fn of(code: Option<i32>, answered: bool, beside: impl FnOnce() -> String) -> Relayed {
        if answered {
            return Relayed::Answered;
        }
        let refuses =
            |said: String| REFUSALS.iter().any(|refusal| said.contains(refusal));
        match code == Some(SSH) && refuses(beside()) {
            true => Relayed::Refused,
            false => Relayed::Closed,
        }
    }
}

/// How long a call has to end by itself once its caller is gone.
const ENDS: Duration = Duration::from_secs(10);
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
        let Some(length) = u32::try_from(piece.len()).ok().filter(|length| *length > 0)
        else {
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
            self.left = usize::try_from(u32::from_be_bytes(self.number()?))
                .map_err(io::Error::other)?;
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

/// A call whose input and output a caller has.
pub(crate) trait Relay {
    /// Makes the call for the process at the other end of `caller`: its side goes to the call's input, the call's output and
    /// exit code go back. The call ends with the caller.
    fn relay(&mut self, caller: &UnixStream) -> io::Result<Relayed>;
}

impl Relay for Command {
    fn relay(&mut self, caller: &UnixStream) -> io::Result<Relayed> {
        let mut child = self
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .start_alone()?;
        let (Some(mut input), Some(mut output), Some(mut errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(io::Error::other("the call has no input or output"));
        };
        let beside = thread::spawn(move || {
            let mut said = Vec::new();
            errors.by_ref().take(SAID).read_to_end(&mut said)?;
            // The rest is read too, or a call that says much would stand before a full pipe.
            io::copy(&mut errors, &mut io::sink())?;
            Ok::<_, io::Error>(String::from_utf8_lossy(&said).into_owned())
        });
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
            // Its input is closed, at which the call ends by itself and takes its files away.
            let under_way = {
                let mut call = ends.lock().whole();
                matches!(call.try_wait(), Ok(None)).then(|| Exited::watch(&call))
            };
            if under_way.is_some_and(|call| call.within(ENDS).is_err()) {
                let _ = ends.lock().whole().kill();
            }
        });
        let mut says = Pieces(caller);
        let told = io::copy(&mut output, &mut says);
        if told.is_err() {
            // Nobody reads on: the thread above ends the call.
            drop(output);
            caller.shutdown(Shutdown::Both)?;
        }
        // The wait goes without the lock, which the thread above needs to end the call.
        let exited = Exited::watch(&child.lock().whole());
        if let Ok(ended) = exited.within(Duration::MAX) {
            ended?;
        }
        let status = child.lock().whole().wait()?;
        let answered = told? > 0;
        let said = || beside.join().ok().and_then(Result::ok).unwrap_or_default();
        let relayed = Relayed::of(status.code(), answered, said);
        says.end(match relayed {
            Relayed::Refused => REFUSED,
            Relayed::Answered | Relayed::Closed => status.code().unwrap_or(-1),
        })?;
        caller.shutdown(Shutdown::Write)?;
        Ok(relayed)
    }
}
