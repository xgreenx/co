//! One HTTP/1.1 request on a connection a local proxy opened: its head parsed by `httparse`, its body read to its
//! `Content-Length`. The listener that reads it sets each deadline and size.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The most headers a head may carry.
const HEADERS_MAX: usize = 64;
/// The most bytes one read of a body takes.
const CHUNK: usize = 16 * 1024;

/// Why a request was not read. No reason carries text the request sent: it names a header or a size, never a value.
#[derive(Debug, thiserror::Error)]
pub enum RequestError {
    /// The connection failed or its deadline passed.
    #[error("the connection was not read: {0}")]
    Read(#[from] io::Error),
    /// The connection closed before a whole head.
    #[error("the connection closed before a whole head")]
    Closed,
    /// The head passed its size.
    #[error("a head too large")]
    HeadTooLarge,
    /// The head is no HTTP/1.1.
    #[error("a head that does not parse: {0}")]
    Malformed(#[from] httparse::Error),
    /// A header given twice.
    #[error("two {0} headers")]
    Twice(&'static str),
    /// A header that is not text.
    #[error("a {0} header that is not text")]
    NotText(&'static str),
    /// A chunked body.
    #[error("a chunked body")]
    Chunked,
    /// No length, or one that is no number.
    #[error("no content-length")]
    NoLength,
    /// A body over the listener's cap.
    #[error("a body of {0} bytes, over the cap")]
    TooLarge(usize),
    /// A body the bodies being read leave no room for.
    #[error("a body holding {0} bytes, past what the bodies being read leave")]
    Busy(usize),
    /// More bytes than the body's length.
    #[error("bytes past the body")]
    Trailing,
}

/// A connection whose reads end by a deadline, so a slow sender holds it for no longer; its answer has a time of its own.
pub struct Connection {
    stream: TcpStream,
    deadline: Instant,
}

impl Connection {
    /// `stream`, read until `deadline`.
    pub fn new(stream: TcpStream, deadline: Instant) -> Connection {
        Connection { stream, deadline }
    }

    /// Reads from now on end by `deadline`.
    pub fn until(&mut self, deadline: Instant) {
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
    pub fn body(&mut self, mut rest: Vec<u8>, length: usize, reserved: &mut Reserved) -> Result<Vec<u8>, RequestError> {
        if rest.len() > length {
            return Err(RequestError::Trailing);
        }
        reserved.hold(rest.capacity())?;
        let mut chunk = [0; CHUNK];
        while rest.len() < length {
            let want = CHUNK.min(length - rest.len());
            let read = self.read(&mut chunk[..want])?;
            if read == 0 {
                return Err(RequestError::Read(io::Error::from(io::ErrorKind::UnexpectedEof)));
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

    /// Writes `answer` and closes the connection's write side. A reader that takes no byte for `stalled` ends it.
    pub fn answer(&mut self, answer: &[u8], stalled: Duration) -> io::Result<()> {
        self.stream.set_write_timeout(Some(stalled))?;
        self.stream.write_all(answer)?;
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
pub struct RequestHead {
    method: String,
    path: String,
    headers: Vec<(String, Vec<u8>)>,
    /// The start of the body, read with the head.
    pub rest: Vec<u8>,
}

impl RequestHead {
    /// Reads the head off `connection`: about `max` bytes at most, and 64 headers.
    pub fn read(connection: &mut Connection, max: usize) -> Result<RequestHead, RequestError> {
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0; 4096];
        loop {
            let read = connection.read(&mut chunk)?;
            if read == 0 {
                return Err(RequestError::Closed);
            }
            buf.extend_from_slice(&chunk[..read]);
            let mut headers = [httparse::EMPTY_HEADER; HEADERS_MAX];
            let mut request = httparse::Request::new(&mut headers);
            match request.parse(&buf) {
                Ok(httparse::Status::Complete(end)) => {
                    let head = RequestHead {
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
                Ok(httparse::Status::Partial) if buf.len() < max => {}
                Ok(httparse::Status::Partial) => return Err(RequestError::HeadTooLarge),
                Err(e) => return Err(RequestError::from(e)),
            }
        }
    }

    /// The method, as sent.
    pub fn method(&self) -> &str {
        &self.method
    }

    /// The path with its query, as sent.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The one header named `name`, lowercase, as text; two of a name refuse, so no proxy and listener read
    /// different ones.
    pub fn one(&self, name: &'static str) -> Result<Option<&str>, RequestError> {
        let mut named = self.headers.iter().filter(|(header, _)| header == name);
        let value = named.next();
        if named.next().is_some() {
            return Err(RequestError::Twice(name));
        }
        value
            .map(|(_, value)| std::str::from_utf8(value).map_err(|_| RequestError::NotText(name)))
            .transpose()
    }

    /// The body's length from `Content-Length`, at most `max`; a chunked body refuses.
    pub fn length(&self, max: usize) -> Result<usize, RequestError> {
        if self.one("transfer-encoding")?.is_some() {
            return Err(RequestError::Chunked);
        }
        let length = self.one("content-length")?.ok_or(RequestError::NoLength)?;
        let length = length.parse::<usize>().map_err(|_| RequestError::NoLength)?;
        if length > max {
            return Err(RequestError::TooLarge(length));
        }
        Ok(length)
    }
}

/// The body bytes a listener's connections hold together, counted as they arrive: a sender holds only what it sent.
pub struct Bodies {
    held: Mutex<usize>,
    max: usize,
}

impl Bodies {
    /// Room for `max` bytes.
    pub fn new(max: usize) -> Bodies {
        Bodies {
            held: Mutex::new(0),
            max,
        }
    }

    /// A reservation holding nothing yet.
    pub fn reserve(&self) -> Reserved<'_> {
        Reserved { bodies: self, held: 0 }
    }
}

/// The bytes one body holds, given back when dropped.
pub struct Reserved<'b> {
    bodies: &'b Bodies,
    held: usize,
}

impl Reserved<'_> {
    /// Holds `bytes` in all, or `Busy` when the bodies being read leave fewer.
    fn hold(&mut self, bytes: usize) -> Result<(), RequestError> {
        let more = bytes.saturating_sub(self.held);
        let mut held = self.bodies.held.lock().unwrap_or_else(PoisonError::into_inner);
        *held = held
            .checked_add(more)
            .filter(|total| *total <= self.bodies.max)
            .ok_or(RequestError::Busy(bytes))?;
        self.held += more;
        Ok(())
    }
}

impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        *self.bodies.held.lock().unwrap_or_else(PoisonError::into_inner) -= self.held;
    }
}
