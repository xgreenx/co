//! A request read off a socket and its answer: what a request without a body may carry, and how long a slow reader holds
//! an answer.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::{Duration, Instant};

use co_watch::request::{Connection, RequestError, RequestHead};

/// More bytes than a socket holds for a reader that does not take them.
const LARGE: usize = 8 * 1024 * 1024;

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

/// Break: give each write the whole time again, and a reader that takes a little now and then never ends its answer.
#[test]
fn a_reader_that_takes_a_little_at_a_time_holds_an_answer_until_its_deadline() {
    let (mut reader, taken) = UnixStream::pair().expect("two ends");
    let reading = thread::spawn(move || {
        let mut some = [0; 4096];
        while reader.read(&mut some).is_ok_and(|read| read > 0) {
            thread::sleep(Duration::from_millis(5));
        }
    });
    let started = Instant::now();
    let mut connection = Connection::new(taken, started);
    let error = connection
        .answer(&vec![0; LARGE], started + Duration::from_millis(200))
        .expect_err("the answer is cut");
    assert!(
        matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock),
        "{error}"
    );
    drop(connection);
    reading.join().expect("the reader ends with the connection");
}
