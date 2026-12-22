//! One HTTP/1.1 request on a connection the tunnel opened: its head parsed by `httparse`, its body read to its
//! `Content-Length`, all within one deadline for the whole connection.

use crate::hook::refused::Refused;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The largest head read: the request line and every header.
const HEAD_MAX: usize = 16 * 1024;
/// The most headers a head may carry.
const HEADERS_MAX: usize = 64;
/// The largest body read: GitHub caps a delivery's payload at 25 MB.
pub const BODY_MAX: usize = 25 * 1024 * 1024;
/// The most body bytes all connections may hold at once, counted as they arrive: one body at GitHub's cap fits, and a
/// sender holds only what it sent, so an unsigned one pays in bandwidth for each byte held before the signature check.
pub const BODIES: usize = 32 * 1024 * 1024;
/// The most bytes one read of a body takes.
const CHUNK: usize = 16 * 1024;
/// The one path the listener answers.
pub(crate) const PATH: &str = "/github";
/// How long writing the answer may take.
const ANSWER_WRITE: Duration = Duration::from_secs(1);

/// A connection whose reads end by a deadline counted from accept, the head's first and then the body's, so a slow
/// sender holds a slot for no longer; its answer has a write deadline of its own.
pub(crate) struct Connection {
    stream: TcpStream,
    deadline: Instant,
}

impl Connection {
    /// `stream`, read until `deadline`.
    pub(crate) fn new(stream: TcpStream, deadline: Instant) -> Connection {
        Connection { stream, deadline }
    }

    /// Reads from now on end by `deadline`.
    pub(crate) fn until(&mut self, deadline: Instant) {
        self.deadline = deadline;
    }

    /// The time left, or `TimedOut` once the deadline passed.
    fn left(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
    }

    /// The body: `rest`, the bytes read past the head, then the remainder up to `length`, each byte held counted in
    /// `reserved` before it is kept, so a length no sender fills holds no memory. More bytes than `length` already
    /// read refuse: one connection carries one request.
    pub(crate) fn body(
        &mut self,
        mut rest: Vec<u8>,
        length: usize,
        reserved: &mut Reserved,
    ) -> Result<Vec<u8>, Refused> {
        if rest.len() > length {
            return Err(Refused::Trailing);
        }
        reserved.hold(rest.capacity())?;
        let mut chunk = [0; CHUNK];
        while rest.len() < length {
            let want = CHUNK.min(length - rest.len());
            let read = self.read(&mut chunk[..want]).map_err(Refused::Read)?;
            if read == 0 {
                return Err(Refused::Read(io::Error::from(io::ErrorKind::UnexpectedEof)));
            }
            let needed = rest.len() + read;
            if needed > rest.capacity() {
                let grown = needed.max(rest.capacity() * 2).min(length);
                reserved.hold(grown)?;
                rest.reserve_exact(grown - rest.len());
            }
            rest.extend_from_slice(&chunk[..read]);
        }
        Ok(rest)
    }

    /// Writes `answer` and closes the connection's write side.
    pub(crate) fn answer(&mut self, answer: &str) -> io::Result<()> {
        self.stream.set_write_timeout(Some(ANSWER_WRITE))?;
        self.stream.write_all(answer.as_bytes())?;
        self.stream.shutdown(Shutdown::Write)
    }
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.left()?))?;
        self.stream.read(buf)
    }
}

/// A request's head: its method, path and headers, and the bytes read past it.
pub(crate) struct Head {
    method: String,
    path: String,
    headers: Vec<(String, Vec<u8>)>,
    /// The start of the body, read with the head.
    pub(crate) rest: Vec<u8>,
}

impl Head {
    /// Reads the head off `connection`: up to [`HEAD_MAX`] bytes and [`HEADERS_MAX`] headers.
    pub(crate) fn read(connection: &mut Connection) -> Result<Head, Refused> {
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0; 4096];
        loop {
            let read = connection.read(&mut chunk).map_err(Refused::Read)?;
            if read == 0 {
                return Err(Refused::Closed);
            }
            buf.extend_from_slice(&chunk[..read]);
            let mut headers = [httparse::EMPTY_HEADER; HEADERS_MAX];
            let mut request = httparse::Request::new(&mut headers);
            match request.parse(&buf) {
                Ok(httparse::Status::Complete(end)) => {
                    let head = Head {
                        method: request.method.unwrap_or_default().to_owned(),
                        path: request.path.unwrap_or_default().to_owned(),
                        headers: request
                            .headers
                            .iter()
                            .map(|header| (header.name.to_ascii_lowercase(), header.value.to_vec()))
                            .collect(),
                        rest: buf[end..].to_vec(),
                    };
                    return Ok(head);
                }
                Ok(httparse::Status::Partial) if buf.len() < HEAD_MAX => {}
                Ok(httparse::Status::Partial) => return Err(Refused::HeadTooLarge),
                Err(e) => return Err(Refused::Malformed(e)),
            }
        }
    }

    /// Whether it is a POST to [`PATH`].
    pub(crate) fn is_hook(&self) -> bool {
        self.method == "POST" && self.path == PATH
    }

    /// The one header named `name`, lowercase, as text; two of a name refuse, so no proxy and listener read
    /// different ones.
    pub(crate) fn one(&self, name: &'static str) -> Result<Option<&str>, Refused> {
        let mut named = self.headers.iter().filter(|(header, _)| header == name);
        let value = named.next();
        if named.next().is_some() {
            return Err(Refused::Twice(name));
        }
        value
            .map(|(_, value)| std::str::from_utf8(value).map_err(|_| Refused::NotText(name)))
            .transpose()
    }

    /// The body's length from `Content-Length`, at most [`BODY_MAX`]; a chunked body refuses.
    pub(crate) fn length(&self) -> Result<usize, Refused> {
        if self.one("transfer-encoding")?.is_some() {
            return Err(Refused::Chunked);
        }
        let length = self.one("content-length")?.ok_or(Refused::NoLength)?;
        let length = length.parse::<usize>().map_err(|_| Refused::NoLength)?;
        if length > BODY_MAX {
            return Err(Refused::TooLarge(length));
        }
        Ok(length)
    }
}

/// The body bytes the connections hold, at most [`BODIES`].
#[derive(Default)]
pub(crate) struct Bodies {
    held: Mutex<usize>,
}

impl Bodies {
    /// A reservation holding nothing yet.
    pub(crate) fn reserve(&self) -> Reserved<'_> {
        Reserved { bodies: self, held: 0 }
    }
}

/// The bytes one body holds, given back when dropped.
pub(crate) struct Reserved<'b> {
    bodies: &'b Bodies,
    held: usize,
}

impl Reserved<'_> {
    /// Holds `bytes` in all, or `Busy` when the bodies being read leave fewer.
    fn hold(&mut self, bytes: usize) -> Result<(), Refused> {
        let more = bytes.saturating_sub(self.held);
        let mut held = self.bodies.held.lock().unwrap_or_else(PoisonError::into_inner);
        *held = held
            .checked_add(more)
            .filter(|total| *total <= BODIES)
            .ok_or(Refused::Busy(bytes))?;
        self.held += more;
        Ok(())
    }
}

impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        *self.bodies.held.lock().unwrap_or_else(PoisonError::into_inner) -= self.held;
    }
}
