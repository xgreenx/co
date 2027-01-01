//! The check that a vendor CLI's on-machine service asks for its token: a probe reads a port's answer to a tokenless
//! request, `401` alone standing for a service that asks for a token. The port finder, which runs on macOS, is tested
//! under `macos`.

use std::{
    io::{
        Read as _,
        Write as _,
    },
    net::{
        Shutdown,
        TcpListener,
    },
    thread,
};

use co_staff::harness::guard::{
    Answer,
    probe,
};

/// A server on a loopback port that answers each connection with `status` as its HTTP status line, over plain HTTP. It
/// answers several connections, since a probe first offers TLS (which this plaintext server fails) and then asks again.
fn http_server(status: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let port = listener.local_addr().expect("its address").port();
    thread::spawn(move || {
        let answer = format!(
            "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        for _ in 0..4 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buffer = [0_u8; 2048];
            let _ = stream.read(&mut buffer);
            let _ = stream.write_all(answer.as_bytes());
            let _ = stream.shutdown(Shutdown::Both);
        }
    });
    port
}

#[test]
fn a_port_that_asks_for_a_token_is_refused() {
    let port = http_server("401 Unauthorized");
    assert_eq!(probe(port), Answer::Refused);
}

#[test]
fn a_port_that_answers_without_a_token_is_open() {
    for status in ["200 OK", "404 Not Found", "415 Unsupported Media Type"] {
        let port = http_server(status);
        let code = status
            .split_whitespace()
            .next()
            .and_then(|code| code.parse().ok())
            .expect("a status code");
        assert_eq!(probe(port), Answer::Open(code), "{status}");
    }
}
