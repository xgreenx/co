//! What `co webhook` logs of the requests it refuses. Its lines come from threads of its own, so the test runs
//! itself in a child, which has its process's log to itself.

use std::{
    env,
    fs,
    io::{
        Read,
        Write,
    },
    net::{
        TcpListener,
        TcpStream,
    },
    os::unix::fs::PermissionsExt,
    process::Command,
    sync::Arc,
    thread,
    time::Duration,
};

use co_core::daemon::{
    Daemon,
    Unanswered,
};
use co_fixtures::logs::Warnings;
use co_watch::hook::{
    Deadlines,
    Listener,
    Secret,
    Status,
};
use serde_json::value::RawValue;

/// Set in the child the test runs itself in.
const CHILD: &str = "CO_TEST_REFUSALS_CHILD";
const TEST: &str =
    "refusals::a_thousand_unsigned_requests_are_one_line_a_minute_with_their_count";

/// A daemon that no request here reaches.
struct Down;

impl Daemon for Down {
    fn ask_line(
        &self,
        _: &str,
        _: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        Err(Unanswered::NotRunning)
    }
}

/// Break: write a line at each refusal, and a thousand requests are a thousand lines; drop the counts the listener ends
/// with, and the last minute's are in none.
#[test]
fn a_thousand_unsigned_requests_are_one_line_a_minute_with_their_count() {
    if env::var_os(CHILD).is_none() {
        let ran = Command::new(env::current_exe().expect("this program"))
            .args(["--exact", TEST])
            .env(CHILD, "1")
            .output()
            .expect("the test in its own process");
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let secrets = tempfile::tempdir().expect("a folder");
    let path = secrets.path().join("secret");
    fs::write(&path, "5c".repeat(32)).expect("a secret");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("its mode");
    let listener = Listener::new(
        Secret::read(&path).expect("the secret"),
        Down,
        Deadlines::default(),
    );
    let tcp = Arc::new(TcpListener::bind("127.0.0.1:0").expect("a port"));
    let address = tcp.local_addr().expect("its address");
    let log = Warnings::everywhere();
    let served = Arc::clone(&tcp);
    let serving = thread::spawn(move || listener.serve(&served));

    for _ in 0..1000 {
        let mut stream = TcpStream::connect(address).expect("a connection");
        stream
            .write_all(b"POST /github HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
            .expect("a request");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("an answer");
        assert_eq!(answer, Status::Unauthorized.answer());
    }
    // With nothing to accept, the listener ends after one more connection.
    tcp.set_nonblocking(true)
        .expect("a port that does not wait");
    drop(TcpStream::connect(address).expect("a last connection"));
    serving.join().expect("the listener");

    let text = log.text();
    let refused: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("refused"))
        .collect();
    assert!((1..=2).contains(&refused.len()), "{text}");
    let unsigned = |line: &&str| -> u64 {
        let before = line.split(" unsigned").next().expect("the line's start");
        let count = before.rsplit(|c: char| !c.is_ascii_digit()).next();
        count.and_then(|count| count.parse().ok()).unwrap_or(0)
    };
    assert_eq!(refused.iter().map(unsigned).sum::<u64>(), 1000, "{text}");
}
