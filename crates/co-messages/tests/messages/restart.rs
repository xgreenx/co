//! A route that only reads, cut after its ask by a daemon restart (`co update` restarts the daemon under every
//! member's commands), is asked again once the daemon is back.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use co_core::At;
use co_core::company::OWNER;
use co_core::daemon::{Reply, Request, Route, Socket, ask};
use co_fixtures::member_name;
use co_messages::envelope::{MessageId, Received, ShowRoute, StandsRoute};
use co_messages::messages::record::Sent;
use co_messages::queue::{Item, OpenRoute};
use serde::Serialize;
use serde::de::IgnoredAny;
use tempfile::TempDir;

/// How long each ask waits for its answer.
const DEADLINE: Duration = Duration::from_secs(10);

/// A daemon the test plays on a real socket, restarted once: the first takes an ask whole and ends without an answer;
/// the second, bound under the same name, answers.
struct Restarting {
    /// The socket's folder, removed when the test ends.
    folder: TempDir,
}

impl Restarting {
    /// A socket path in a folder short enough for a socket's address.
    fn new() -> Restarting {
        let folder = tempfile::Builder::new()
            .prefix("co-")
            .tempdir_in("/tmp")
            .expect("a short folder");
        Restarting { folder }
    }

    fn path(&self) -> PathBuf {
        self.folder.path().join("d.sock")
    }

    fn socket(&self) -> Socket {
        Socket::at(self.path()).expect("a short path")
    }

    /// Binds the socket as `co daemon` does, under a name of its own renamed over the socket's, replacing a file a
    /// stopped daemon left.
    fn bind(path: &Path) -> UnixListener {
        let staged = path.with_extension("sock.next");
        let listener = UnixListener::bind(&staged).expect("the socket binds");
        fs::rename(&staged, path).expect("the socket takes its name");
        listener
    }

    /// Takes one connection on `listener` and the route its request line names.
    fn take(listener: &UnixListener) -> (UnixStream, String) {
        let (stream, _) = listener.accept().expect("a connection");
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).expect("a request line");
        let request: Request<IgnoredAny> = serde_json::from_str(&line).expect("a request");
        (stream, request.route)
    }

    /// The restart: the first daemon, bound before this returns, closes the call after its whole ask; the second
    /// answers `answer`. Joined, the routes each was asked.
    fn serve<A: Serialize + Send + 'static>(&self, answer: A) -> JoinHandle<[String; 2]> {
        let path = self.path();
        let first = Restarting::bind(&path);
        thread::spawn(move || {
            let (cut, one) = Restarting::take(&first);
            // The daemon's process ends: its socket's file stays until the next one replaces it.
            drop((cut, first));
            let second = Restarting::bind(&path);
            let (stream, two) = Restarting::take(&second);
            let line = serde_json::to_string(&Reply::Answer(answer)).expect("a reply serializes");
            (&stream)
                .write_all(format!("{line}\n").as_bytes())
                .expect("the reply is written");
            [one, two]
        })
    }
}

fn id(text: &str) -> MessageId {
    text.parse().expect("an id")
}

fn at() -> At {
    "2026-12-18T18:40:19+00:00".parse().expect("a moment")
}

/// Break: `OpenRoute::WRITES` true; every forward command's queue check refuses as lost.
#[test]
fn a_queue_read_a_restart_cuts_after_its_ask_is_asked_again() {
    let daemon = Restarting::new();
    let open = vec![Item::Ask {
        id: id("M-202131"),
        from: member_name("lead-2"),
        at: at(),
        review: None,
    }];
    let restart = daemon.serve(open.clone());
    let answer = ask::<OpenRoute>(&daemon.socket(), &(), DEADLINE).expect("the restarted daemon answers");
    assert_eq!(answer, open);
    assert_eq!(
        restart.join().expect("the daemon ran"),
        [OpenRoute::NAME, OpenRoute::NAME]
    );
}

/// Break: `ShowRoute::WRITES` true; `co msg show` refuses as lost.
#[test]
fn a_shown_message_a_restart_cuts_after_its_ask_is_asked_again() {
    let daemon = Restarting::new();
    let sent = Sent {
        id: id("M-202131"),
        at: at(),
        sender: "local_lead".into(),
        name: "lead-2".into(),
        to: vec!["local_dev".into()],
        address: "local_dev".into(),
        text: "Which base?".into(),
        meeting: None,
        notice: false,
        no_deadline: false,
        answer: false,
        reply: None,
        asks_back: false,
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
    };
    let shown = Received::of(&sent, str::to_owned).expect("a message a session receives");
    let restart = daemon.serve(shown.clone());
    let answer = ask::<ShowRoute>(&daemon.socket(), &sent.id, DEADLINE).expect("the restarted daemon answers");
    assert_eq!(answer, shown);
    assert_eq!(
        restart.join().expect("the daemon ran"),
        [ShowRoute::NAME, ShowRoute::NAME]
    );
}

/// Break: `StandsRoute::WRITES` true; `co msg inbox` and `co msg wait` refuse as lost before their own output.
#[test]
fn a_stands_read_a_restart_cuts_after_its_ask_is_asked_again() {
    let daemon = Restarting::new();
    let hold = Some(format!("{OWNER} holds the staff until 19:00"));
    let restart = daemon.serve(hold.clone());
    let answer = ask::<StandsRoute>(&daemon.socket(), &(), DEADLINE).expect("the restarted daemon answers");
    assert_eq!(answer, hold);
    assert_eq!(
        restart.join().expect("the daemon ran"),
        [StandsRoute::NAME, StandsRoute::NAME]
    );
}
