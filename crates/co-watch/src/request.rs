//! One HTTP/1.1 request on a connection a local proxy opened: its head parsed by `httparse`, its body read to its
//! `Content-Length`. The listener that reads it sets each deadline and size.

use std::{
    io::{
        self,
        Read,
        Write,
    },
    net::{
        Shutdown,
        TcpStream,
    },
    os::unix::net::UnixStream,
    sync::Mutex,
    time::{
        Duration,
        Instant,
    },
};

use co_core::Whole as _;

use co_core::Deadline as _;

/// The most headers a head may carry.
const HEADERS_MAX: usize = 64;
/// The most bytes one read of a body takes.
const CHUNK: usize = 16 * 1024;
/// The most bytes one write hands the socket. The system gives each wait inside a write the whole time again, so a
/// large write to a slow reader would outlast its deadline; this many wait once.
const PIECE: usize = 2048;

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
    Twice(String),
    /// A header that is not text.
    #[error("a {0} header that is not text")]
    NotText(String),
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
    /// A body on a request that has none.
    #[error("a body where none belongs")]
    Unwanted,
    /// What takes the body did not take it.
    #[error("the body was not kept: {0}")]
    Kept(io::Error),
    /// More bytes than the body's length.
    #[error("bytes past the body")]
    Trailing,
}

/// A socket a listener accepts, whose reads and writes can each be given a time.
pub trait Stream: Read + Write {
    /// The next reads take at most `time` each.
    fn read_within(&self, time: Duration) -> io::Result<()>;
    /// The next writes take at most `time` each.
    fn write_within(&self, time: Duration) -> io::Result<()>;
    /// Closes the write side: the reader has the whole answer.
    fn finish(&self) -> io::Result<()>;
}

impl Stream for TcpStream {
    fn read_within(&self, time: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(time))
    }

    fn write_within(&self, time: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(time))
    }

    fn finish(&self) -> io::Result<()> {
        self.shutdown(Shutdown::Write)
    }
}

impl Stream for UnixStream {
    fn read_within(&self, time: Duration) -> io::Result<()> {
        self.set_read_timeout(Some(time))
    }

    fn write_within(&self, time: Duration) -> io::Result<()> {
        self.set_write_timeout(Some(time))
    }

    fn finish(&self) -> io::Result<()> {
        self.shutdown(Shutdown::Write)
    }
}

/// A connection whose reads and writes end by a deadline, so a slow sender or reader holds it for no longer.
pub struct Connection<S> {
    stream: S,
    deadline: Instant,
}

impl<S: Stream> Connection<S> {
    /// `stream`, read until `deadline`.
    pub fn new(stream: S, deadline: Instant) -> Connection<S> {
        Connection { stream, deadline }
    }

    /// Reads and writes from now on end by `deadline`.
    pub fn until(&mut self, deadline: Instant) {
        self.deadline = deadline;
    }

    /// The time left, or `TimedOut` once the deadline passed.
    fn left(&self) -> io::Result<Duration> {
        self.deadline
            .left()
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
    }

    /// The body: `rest`, the bytes read past the head, then the remainder up to `length`, each byte held counted in
    /// `reserved` before it is kept, so a length no sender fills holds no memory. More bytes than `length` already
    /// read refuse: one connection carries one request.
    pub fn body(
        &mut self,
        mut rest: Vec<u8>,
        length: usize,
        reserved: &mut Reserved,
    ) -> Result<Vec<u8>, RequestError> {
        if rest.len() > length {
            return Err(RequestError::Trailing);
        }
        reserved.hold(rest.capacity())?;
        self.parts(length - rest.len(), |part| {
            let needed = rest.len() + part.len();
            if needed > rest.capacity() {
                let grown = needed.max(rest.capacity() * 2).min(length);
                reserved.hold(grown)?;
                rest.reserve_exact(grown - rest.len());
            }
            rest.extend_from_slice(part);
            Ok(())
        })?;
        Ok(rest)
    }

    /// Hands `into` the body as it arrives: `rest`, the bytes read past the head, then the remainder up to `length`. None
    /// of it is held.
    pub fn body_into(
        &mut self,
        rest: &[u8],
        length: usize,
        into: &mut impl Write,
    ) -> Result<(), RequestError> {
        let left = length
            .checked_sub(rest.len())
            .ok_or(RequestError::Trailing)?;
        into.write_all(rest).map_err(RequestError::Kept)?;
        self.parts(left, |part| {
            into.write_all(part).map_err(RequestError::Kept)
        })
    }

    /// Hands `into` the next `left` bytes, each part as it arrives.
    fn parts(
        &mut self,
        mut left: usize,
        mut into: impl FnMut(&[u8]) -> Result<(), RequestError>,
    ) -> Result<(), RequestError> {
        let mut chunk = [0; CHUNK];
        while left > 0 {
            let read = self.read(&mut chunk[..CHUNK.min(left)])?;
            if read == 0 {
                return Err(RequestError::Read(io::Error::from(
                    io::ErrorKind::UnexpectedEof,
                )));
            }
            into(&chunk[..read])?;
            left -= read;
        }
        Ok(())
    }

    /// Writes `head`, then all of `body`, by `deadline`, and closes the connection's write side.
    pub fn answer_from(
        &mut self,
        head: &[u8],
        body: &mut impl Read,
        deadline: Instant,
    ) -> io::Result<()> {
        self.until(deadline);
        self.write_all(head)?;
        io::copy(body, self)?;
        self.stream.finish()
    }

    /// Writes `answer` and closes the connection's write side. A reader that has not taken all of it by `deadline`
    /// gets no more, however steadily it reads.
    pub fn answer(&mut self, answer: &[u8], deadline: Instant) -> io::Result<()> {
        self.until(deadline);
        self.write_all(answer)?;
        self.stream.finish()
    }
}

impl<S: Stream> Read for Connection<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.read_within(self.left()?)?;
        self.stream.read(buf)
    }
}

impl<S: Stream> Write for Connection<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write_within(self.left()?)?;
        self.stream.write(&buf[..buf.len().min(PIECE)])
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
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
    pub fn read<S: Stream>(
        connection: &mut Connection<S>,
        max: usize,
    ) -> Result<RequestHead, RequestError> {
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
                            .map(|header| {
                                (header.name.to_ascii_lowercase(), header.value.to_vec())
                            })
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

    /// The one header named `name`, in capitals or not, as text; two of a name refuse, so no proxy and listener read
    /// different ones.
    pub fn one(&self, name: &str) -> Result<Option<&str>, RequestError> {
        let mut named = self
            .headers
            .iter()
            .filter(|(header, _)| header.eq_ignore_ascii_case(name));
        let value = named.next();
        if named.next().is_some() {
            return Err(RequestError::Twice(name.to_owned()));
        }
        value
            .map(|(_, value)| {
                std::str::from_utf8(value)
                    .map_err(|_| RequestError::NotText(name.to_owned()))
            })
            .transpose()
    }

    /// Refuses a request that has a body or announces one, of no bytes too: a proxy and a listener could disagree on
    /// where such a request ends.
    pub fn bodiless(&self) -> Result<(), RequestError> {
        if self.one("transfer-encoding")?.is_some() {
            return Err(RequestError::Chunked);
        }
        if self.one("content-length")?.is_some() || !self.rest.is_empty() {
            return Err(RequestError::Unwanted);
        }
        Ok(())
    }

    /// The body's length from `Content-Length`, at most `max`; a chunked body refuses.
    pub fn length(&self, max: usize) -> Result<usize, RequestError> {
        if self.one("transfer-encoding")?.is_some() {
            return Err(RequestError::Chunked);
        }
        let length = self.one("content-length")?.ok_or(RequestError::NoLength)?;
        let length = length
            .parse::<usize>()
            .map_err(|_| RequestError::NoLength)?;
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
        Reserved {
            bodies: self,
            held: 0,
        }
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
        let mut held = self.bodies.held.lock().whole();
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
        *self.bodies.held.lock().whole() -= self.held;
    }
}
