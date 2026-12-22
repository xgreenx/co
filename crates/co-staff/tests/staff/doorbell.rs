//! The doorbell: the line a ring writes on a session's socket, and each way a ring reaches no session.

use std::fs;
use std::io::Read;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use co_core::CompanySession;
use co_messages::messages::Ring;
use co_staff::doorbell::{Doorbell, RING_TIMEOUT};
use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use nix::sys::socket::{AddressFamily, Backlog, SockFlag, SockType, UnixAddr, bind, listen, socket};
use tempfile::TempDir;

/// A session id in the store's spelling.
fn session(id: &str) -> CompanySession {
    id.parse().expect("a company session")
}

/// The folder sessions listen in, each on `<session>.sock`.
struct Sockets(TempDir);

impl Sockets {
    fn new() -> Sockets {
        Sockets(tempfile::tempdir().expect("a folder"))
    }

    fn path(&self, session: &str) -> PathBuf {
        self.0.path().join(format!("{session}.sock"))
    }

    /// The doorbell of these sockets, a ring waiting at most `timeout`.
    fn doorbell(&self, timeout: Duration) -> Doorbell {
        Doorbell::at(self.0.path(), timeout)
    }

    fn bind(&self, session: &str) -> UnixListener {
        UnixListener::bind(self.path(session)).expect("the socket binds")
    }

    /// A session that listens: the lines of the first connection, once it closes.
    fn heard(&self, session: &str) -> JoinHandle<String> {
        let listener = self.bind(session);
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a ring connects");
            let mut line = String::new();
            stream.read_to_string(&mut line).expect("the ring reads");
            line
        })
    }

    /// A session that listens and never accepts, its backlog one connection long.
    fn never_accepting(&self, session: &str) -> OwnedFd {
        let listener = socket(AddressFamily::Unix, SockType::Stream, SockFlag::empty(), None).expect("a socket");
        let path = UnixAddr::new(&self.path(session)).expect("a socket path");
        bind(listener.as_raw_fd(), &path).expect("the socket binds");
        listen(&listener, Backlog::new(1).expect("a backlog")).expect("the socket listens");
        listener
    }
}

#[test]
fn a_ring_writes_the_line_python_writes_and_the_session_takes_it() {
    let sockets = Sockets::new();
    let heard = sockets.heard("local_x-1");
    let doorbell: &dyn Ring = &sockets.doorbell(RING_TIMEOUT);
    assert!(doorbell.ring(&session("local_x-1")));
    assert_eq!(
        heard.join().expect("the listener ends"),
        "{\"v\": 1, \"to\": \"local_x-1\"}\n"
    );
}

#[test]
fn a_folder_with_nothing_listening_takes_no_ring() {
    let sockets = Sockets::new();
    assert!(!sockets.doorbell(RING_TIMEOUT).ring(&session("local_x-1")));
    assert!(!Doorbell::at(sockets.0.path().join("missing"), RING_TIMEOUT).ring(&session("local_x-1")));
}

#[test]
fn a_socket_its_session_left_takes_no_ring() {
    let sockets = Sockets::new();
    drop(sockets.bind("local_x-1"));
    assert!(sockets.path("local_x-1").exists());
    assert!(!sockets.doorbell(RING_TIMEOUT).ring(&session("local_x-1")));
}

#[test]
fn a_file_that_is_no_socket_takes_no_ring() {
    let sockets = Sockets::new();
    fs::write(sockets.path("local_x-1"), "").expect("a file");
    assert!(!sockets.doorbell(RING_TIMEOUT).ring(&session("local_x-1")));
}

#[test]
fn a_socket_path_past_the_systems_limit_takes_no_ring() {
    let sockets = Sockets::new();
    let long = session(&format!("local_{}", "x".repeat(200)));
    assert!(!sockets.doorbell(Duration::from_millis(50)).ring(&long));
}

#[test]
fn a_session_that_never_accepts_holds_a_ring_no_longer_than_the_timeout() {
    let sockets = Sockets::new();
    let listener = sockets.never_accepting("local_x-1");
    let timeout = Duration::from_millis(300);
    let doorbell = sockets.doorbell(timeout);
    let missed = (0..64).find_map(|_| {
        let started = Instant::now();
        (!doorbell.ring(&session("local_x-1"))).then(|| started.elapsed())
    });
    drop(listener);
    let waited = missed.expect("a ring past the full backlog is missed");
    assert!(waited < timeout * 4, "the missed ring waited {waited:?}");
}

#[test]
fn a_zero_timeout_still_bounds_the_ring() {
    let sockets = Sockets::new();
    let listener = sockets.never_accepting("local_x-1");
    let doorbell = sockets.doorbell(Duration::ZERO);
    let started = Instant::now();
    let rung: Vec<bool> = (0..64).map(|_| doorbell.ring(&session("local_x-1"))).collect();
    let took = started.elapsed();
    drop(listener);
    assert!(rung.contains(&false));
    assert!(took < Duration::from_secs(5), "64 rings took {took:?}");
}

#[test]
fn a_ring_s_connection_closes_on_exec_so_no_child_holds_it_open() {
    let sockets = Sockets::new();
    let listener = sockets.bind("local_x-1");
    let stream = sockets
        .doorbell(RING_TIMEOUT)
        .open(&session("local_x-1"))
        .expect("a connection");
    drop(listener);
    let flags = fcntl(&stream, FcntlArg::F_GETFD).expect("the descriptor's flags");
    assert!(FdFlag::from_bits_truncate(flags).contains(FdFlag::FD_CLOEXEC));
}
