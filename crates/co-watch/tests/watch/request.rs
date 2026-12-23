//! A request read off a socket and its answer: what a request without a body may carry, and how long a slow reader holds
//! an answer.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use co_watch::request::{Connection, RequestError, RequestHead, Stream};

/// More bytes than one write each could take before the answer's deadline.
const LARGE: usize = 256 * 1024 * 1024;

/// The head of `request`, as a listener reads it.
fn head(request: &str) -> RequestHead {
    let (mut sender, taken) = UnixStream::pair().expect("two ends");
    sender.write_all(request.as_bytes()).expect("the request is sent");
    let mut connection = Connection::new(taken, Instant::now() + Duration::from_secs(10));
    RequestHead::read(&mut connection, 1024).expect("the head")
}

/// Break: look at `Content-Length` alone, and a chunked body or bytes past the head pass for a request without one.
#[test]
fn a_request_without_a_body_announces_none_and_carries_none() {
    assert!(head("GET / HTTP/1.1\r\nHost: page\r\n\r\n").bodiless().is_ok());
    let refused = |request: &str| head(request).bodiless().expect_err("it is refused");
    let empty = refused("GET / HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
    assert!(matches!(empty, RequestError::Unwanted), "{empty}");
    let more = refused("GET / HTTP/1.1\r\n\r\nGET /other HTTP/1.1\r\n\r\n");
    assert!(matches!(more, RequestError::Unwanted), "{more}");
    let chunked = refused("GET / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n");
    assert!(matches!(chunked, RequestError::Chunked), "{chunked}");
}

/// A reader that takes one byte of each write.
struct Slow;

impl Read for Slow {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl Write for Slow {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Ok(1)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Stream for Slow {
    fn read_within(&self, _: Duration) -> io::Result<()> {
        Ok(())
    }

    fn write_within(&self, _: Duration) -> io::Result<()> {
        Ok(())
    }

    fn finish(&self) -> io::Result<()> {
        Ok(())
    }
}

/// Break: give each write the whole time again, and a reader that takes a little at a time gets the whole answer,
/// however long that holds its connection.
#[test]
fn a_reader_that_takes_a_little_at_a_time_holds_an_answer_until_its_deadline() {
    let started = Instant::now();
    let error = Connection::new(Slow, started)
        .answer(&vec![0; LARGE], started + Duration::from_millis(20))
        .expect_err("the answer is cut");
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}
