//! The doorbell: the line a ring writes on a session's socket, and each way a ring reaches no session.

use std::{
    error::Error,
    fs,
    io::{
        BufRead as _,
        BufReader,
        ErrorKind,
        Read,
        Write as _,
    },
    os::{
        fd::{
            AsRawFd,
            OwnedFd,
        },
        unix::net::UnixListener,
    },
    path::PathBuf,
    sync::mpsc,
    thread::{
        self,
        JoinHandle,
    },
    time::Duration,
};

use co_fixtures::{
    company_session,
    daemon::Played,
};
use co_messages::messages::Ring;
use co_staff::{
    card::Hears,
    doorbell::{
        Doorbell,
        RING_TIMEOUT,
    },
};
use co_store::roster::{
    CLAUDE,
    Member,
};
use nix::{
    fcntl::{
        FcntlArg,
        FdFlag,
        fcntl,
    },
    sys::socket::{
        AddressFamily,
        Backlog,
        SockFlag,
        SockType,
        UnixAddr,
        bind,
        listen,
        socket,
    },
};
use tempfile::TempDir;

/// Within this a ring that gives up has come back on a loaded machine too; one that waits without bound has not.
const GIVES_UP: Duration = Duration::from_secs(30);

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

    /// Whether a ring of a session that never accepts was missed, among more rings than its backlog holds, each
    /// waiting at most `timeout`.
    fn missed(&self, timeout: Duration) -> bool {
        let listener = self.never_accepting("local_x-1");
        let doorbell = self.doorbell(timeout);
        let (ended, rung) = mpsc::channel();
        thread::spawn(move || {
            let missed = (0..64).any(|_| !doorbell.ring(&company_session("local_x-1")));
            ended.send(missed).expect("the test waits");
        });
        let missed = rung.recv_timeout(GIVES_UP).expect("each ring comes back");
        drop(listener);
        missed
    }

    /// A session that listens and never accepts, its backlog one connection long.
    fn never_accepting(&self, session: &str) -> OwnedFd {
        let listener = socket(
            AddressFamily::Unix,
            SockType::Stream,
            SockFlag::empty(),
            None,
        )
        .expect("a socket");
        let path = UnixAddr::new(&self.path(session)).expect("a socket path");
        bind(listener.as_raw_fd(), &path).expect("the socket binds");
        listen(&listener, Backlog::new(1).expect("a backlog"))
            .expect("the socket listens");
        listener
    }
}

#[test]
fn a_ring_writes_the_line_python_writes_and_the_session_takes_it() {
    let sockets = Sockets::new();
    let heard = sockets.heard("local_x-1");
    let doorbell: &dyn Ring = &sockets.doorbell(RING_TIMEOUT);
    assert!(doorbell.ring(&company_session("local_x-1")));
    assert_eq!(
        heard.join().expect("the listener ends"),
        "{\"v\": 1, \"to\": \"local_x-1\"}\n"
    );
}

/// Breaks: take the word of a mod that closes without one, or one that says no, for a yes; take one that is slow or is not
/// there for one that passes none on; or wait for the end of the connection in place of the line's.
#[test]
fn a_chat_passes_a_ring_on_where_its_mod_says_so() {
    let answers = [
        (Some("{\"v\":1,\"passes\":true}\n"), Some(true)),
        (Some("{\"v\":1,\"passes\":false}\n"), Some(false)),
        (Some("what\n"), Some(false)),
        (Some(""), Some(false)),
        (None, None),
    ];
    for (answer, passes) in answers {
        let sockets = Sockets::new();
        let listener = sockets.bind("local_x-1");
        let (over, ends) = mpsc::channel::<()>();
        let mod_of_it = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a question connects");
            let mut line = String::new();
            let mut lines = BufReader::new(stream.try_clone().expect("its reader"));
            lines.read_line(&mut line).expect("the question reads");
            stream
                .write_all(answer.unwrap_or_default().as_bytes())
                .expect("the asker reads");
            // The connection of one that says something, or nothing yet, stays open.
            if answer != Some("") {
                ends.recv().expect_err("the test ends it");
            }
            line
        });
        let timeout = match answer {
            Some(_) => GIVES_UP,
            None => Duration::from_millis(50),
        };
        let doorbell: &dyn Ring = &sockets.doorbell(timeout);
        assert_eq!(
            doorbell.passes(&company_session("local_x-1")),
            passes,
            "{answer:?}"
        );
        drop(over);
        assert_eq!(
            mod_of_it.join().expect("the listener ends"),
            "{\"v\": 1, \"asks\": \"passes\"}\n"
        );
    }
    let nobody = Sockets::new().doorbell(RING_TIMEOUT);
    assert_eq!(nobody.passes(&company_session("local_x-1")), None);
}

/// Break: take a listener that ended with the question unread for a mod that passes none on. Linux alone resets the connection
/// of such a one.
#[cfg(target_os = "linux")]
#[test]
fn a_listener_that_ends_before_it_reads_the_question_says_nothing() {
    use nix::sys::socket::{
        MsgFlags,
        recv,
    };
    let sockets = Sockets::new();
    let listener = sockets.bind("local_x-1");
    let ends = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("a question connects");
        let came = recv(stream.as_raw_fd(), &mut [0], MsgFlags::MSG_PEEK);
        assert_eq!(came, Ok(1), "it lies there unread");
    });
    let doorbell: &dyn Ring = &sockets.doorbell(GIVES_UP);
    assert_eq!(doorbell.passes(&company_session("local_x-1")), None);
    ends.join().expect("the listener ends");
}

/// Break: write the ring on the called chat's own socket, where nothing listens.
#[test]
fn a_ring_passed_on_names_the_called_chat_on_the_socket_of_the_one_that_runs() {
    let sockets = Sockets::new();
    let heard = sockets.heard("local_x-1");
    let doorbell: &dyn Ring = &sockets.doorbell(RING_TIMEOUT);
    assert!(doorbell.pass(&company_session("local_x-1"), &company_session("local_y-2")));
    assert_eq!(
        heard.join().expect("the listener ends"),
        "{\"v\": 1, \"to\": \"local_y-2\"}\n"
    );
}

#[test]
fn a_folder_with_nothing_listening_takes_no_ring() {
    let sockets = Sockets::new();
    assert!(
        !sockets
            .doorbell(RING_TIMEOUT)
            .ring(&company_session("local_x-1"))
    );
    assert!(
        !Doorbell::at(sockets.0.path().join("missing"), RING_TIMEOUT)
            .ring(&company_session("local_x-1"))
    );
}

#[test]
fn a_socket_its_session_left_takes_no_ring() {
    let sockets = Sockets::new();
    Played::ended(&sockets.path("local_x-1"));
    assert!(sockets.path("local_x-1").exists());
    assert!(
        !sockets
            .doorbell(RING_TIMEOUT)
            .ring(&company_session("local_x-1"))
    );
}

#[test]
fn a_file_that_is_no_socket_takes_no_ring() {
    let sockets = Sockets::new();
    fs::write(sockets.path("local_x-1"), "").expect("a file");
    assert!(
        !sockets
            .doorbell(RING_TIMEOUT)
            .ring(&company_session("local_x-1"))
    );
}

#[test]
fn a_socket_path_past_the_systems_limit_takes_no_ring() {
    let sockets = Sockets::new();
    let long = company_session(&format!("local_{}", "x".repeat(200)));
    assert!(!sockets.doorbell(Duration::from_millis(50)).ring(&long));
}

/// Break: no send timeout on the socket; a ring past the full backlog never comes back.
#[test]
fn a_session_that_never_accepts_misses_a_ring_at_its_timeout() {
    assert!(Sockets::new().missed(Duration::from_millis(300)));
}

/// Break: a zero passed on as the send timeout, which waits without bound.
#[test]
fn a_zero_timeout_still_bounds_the_ring() {
    assert!(Sockets::new().missed(Duration::ZERO));
}

#[test]
fn a_ring_s_connection_closes_on_exec_so_no_child_holds_it_open() {
    let sockets = Sockets::new();
    let listener = sockets.bind("local_x-1");
    let stream = sockets
        .doorbell(RING_TIMEOUT)
        .open(&company_session("local_x-1"))
        .expect("a connection");
    drop(listener);
    let flags = fcntl(&stream, FcntlArg::F_GETFD).expect("the descriptor's flags");
    assert!(FdFlag::from_bits_truncate(flags).contains(FdFlag::FD_CLOEXEC));
}

/// The card asks for a wait unless the mod listens: a socket whose listener ended is still in its folder, and a launcher
/// takes any connection for a ring. Breaks: take the socket's file for a listener; or ask a launcher's socket.
#[test]
fn a_member_hears_by_its_mod_while_that_listens() -> Result<(), Box<dyn Error>> {
    let sockets = Sockets::new();
    let doorbell = sockets.doorbell(RING_TIMEOUT);
    let member = |harness: &str| -> Result<Member, Box<dyn Error>> {
        Ok(Member {
            session: "local_x-1".to_owned(),
            name: "dev-1".to_owned(),
            role: "developer".to_owned(),
            hired: "2026-12-01T00:00:00+00:00".parse()?,
            persona: String::new(),
            harness: harness.to_owned(),
        })
    };
    let claude = member(CLAUDE)?;
    assert_eq!(Hears::of(&claude, &doorbell), Hears::Wait, "none listened");
    let listener = sockets.bind("local_x-1");
    listener.set_nonblocking(true)?;
    assert_eq!(Hears::of(&member("kimi")?, &doorbell), Hears::Wait);
    let rung = listener.accept().map(drop).map_err(|error| error.kind());
    assert_eq!(rung, Err(ErrorKind::WouldBlock), "a launcher is not rung");
    assert_eq!(Hears::of(&claude, &doorbell), Hears::Mod);
    drop(listener);
    assert!(sockets.path("local_x-1").exists());
    assert_eq!(Hears::of(&claude, &doorbell), Hears::Wait, "it ended");
    Ok(())
}
