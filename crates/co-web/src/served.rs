//! Which commit's page a running server serves, as the server itself says on its socket.

use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use co_core::daemon::Restart;
use co_core::{NotASha, Sha};

use crate::server::COMMIT;

/// How long one answer may take.
const ANSWER: Duration = Duration::from_secs(5);
/// More than the server's whole answer.
const MOST: u64 = 4096;

/// What a server says of its page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Served {
    /// It serves the page of this commit.
    Commit(Sha),
    /// It answers and names none: a program from before servers did, or a page that is no commit's.
    Unnamed,
    /// Nobody answers.
    Nobody,
}

/// The socket of the page's server for whoever comes from the company's own network.
#[derive(Debug)]
pub struct PageSocket(pub PathBuf);

impl PageSocket {
    /// What the server that starts there says, once it serves `commit` or names none; for `within` at most, and then
    /// what it said last. It sleeps until a server binds the socket, never on a clock.
    pub fn serves(&self, commit: &Sha, within: Duration) -> io::Result<Served> {
        let folder = self.0.parent().ok_or(io::ErrorKind::NotFound)?;
        let mut restart = Restart::of(folder, within)?;
        loop {
            let served = self.ask().unwrap_or(Served::Nobody);
            let settled = match &served {
                Served::Commit(serves) => serves == commit || within > Duration::ZERO,
                Served::Unnamed => true,
                Served::Nobody => false,
            };
            if settled || !restart.wait() {
                return Ok(served);
            }
        }
    }

    /// Asks once.
    fn ask(&self) -> io::Result<Served> {
        let mut stream = UnixStream::connect(&self.0)?;
        stream.set_read_timeout(Some(ANSWER))?;
        stream.set_write_timeout(Some(ANSWER))?;
        write!(stream, "GET {COMMIT} HTTP/1.1\r\nHost: co\r\nConnection: close\r\n\r\n")?;
        let mut answer = String::new();
        stream.take(MOST).read_to_string(&mut answer)?;
        if answer.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        let commit: Result<Sha, NotASha> = body.parse();
        Ok(commit.map_or(Served::Unnamed, Served::Commit))
    }
}
