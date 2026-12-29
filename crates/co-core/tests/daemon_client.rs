//! The co daemon's client: one request line out and one reply line back, within the caller's deadline; and the
//! store id and home that name its socket.

use std::{
    fs::{
        self,
        Permissions,
    },
    io::{
        BufRead,
        BufReader,
        Read,
        Write,
    },
    os::unix::{
        fs::PermissionsExt as _,
        net::{
            UnixListener,
            UnixStream,
        },
    },
    path::PathBuf,
    process::Command,
    sync::mpsc,
    thread::{
        self,
        JoinHandle,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Home,
    Refusal,
    company::LAUNCHD_PREFIX,
    daemon::{
        Caller,
        Handler,
        NoSocket,
        Reply,
        Request,
        Route,
        SILENT,
        SOCKET_PATH_MAX,
        Serves,
        Socket,
        Stamp,
        Stamped,
        StoreId,
        StoreKind,
        Unanswered,
        ask,
    },
};
use co_fixtures::daemon::Played;
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::to_raw_value;
use tempfile::TempDir;

const ID: &str = "0123456789abcdef0123456789abcdef";
const SHORT: Duration = Duration::from_millis(300);
/// A deadline that runs out on the reply alone: a loaded machine has sent the whole ask well before it.
const LATE: Duration = Duration::from_secs(2);
const LONG: Duration = Duration::from_secs(10);
/// How long the test's daemon takes from its stop to its bind.
const START: Duration = Duration::from_millis(200);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Said {
    words: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Count {
    count: u32,
}

struct Echo;

impl Route for Echo {
    const NAME: &'static str = "test.echo";
    type Ask = Said;
    type Answer = Said;
}

/// A route that writes nothing, which a cut after its ask asks again.
struct Look;

impl Route for Look {
    const NAME: &'static str = "test.look";
    type Ask = Said;
    type Answer = Said;
    const WRITES: bool = false;
}

fn said(words: &str) -> Said {
    Said {
        words: words.to_owned(),
    }
}

/// A daemon the test plays: a socket in a folder short enough for a socket address, served by one thread.
struct Fake {
    _folder: TempDir,
    path: PathBuf,
}

impl Fake {
    fn new() -> Fake {
        let folder = tempfile::Builder::new()
            .prefix("co-")
            .tempdir_in("/tmp")
            .expect("a short folder");
        let path = folder.path().join("d.sock");
        Fake {
            _folder: folder,
            path,
        }
    }

    /// The socket, whose restart a call waits [`SHORT`] for, so a test of no daemon ends soon.
    fn socket(&self) -> Socket {
        Socket::at(self.path.clone())
            .expect("a short path")
            .restarting_within(SHORT)
    }

    /// Leaves the socket file a stopped daemon leaves.
    fn stopped(&self) {
        Played::ended(&self.path);
    }

    /// Serves one connection with `serve`, which reads the request line itself; the handle gives what it returns.
    fn serve<T: Send + 'static>(
        &self,
        serve: impl FnOnce(UnixStream) -> T + Send + 'static,
    ) -> JoinHandle<T> {
        let listener = UnixListener::bind(&self.path).expect("the socket binds");
        thread::spawn(move || {
            let (stream, _) = listener.accept().expect("a connection");
            serve(stream)
        })
    }

    /// Serves one connection: reads its request line and answers `reply`, sending back the request it read.
    fn answer(&self, reply: String) -> (JoinHandle<()>, mpsc::Receiver<String>) {
        let (sent, heard) = mpsc::channel();
        let server = self.serve(move |stream| {
            let mut request = String::new();
            BufReader::new(&stream)
                .read_line(&mut request)
                .expect("a request line");
            sent.send(request).expect("the test listens");
            (&stream)
                .write_all(reply.as_bytes())
                .expect("the reply is written");
        });
        (server, heard)
    }

    /// Serves one connection with `reply` as the daemon writes it.
    fn reply<T: Serialize>(
        &self,
        reply: &Reply<T>,
    ) -> (JoinHandle<()>, mpsc::Receiver<String>) {
        self.answer(Fake::line(reply))
    }

    /// `reply` as one line.
    fn line<T: Serialize>(reply: &Reply<T>) -> String {
        format!(
            "{}\n",
            serde_json::to_string(reply).expect("a reply serializes")
        )
    }
}

/// The answer to [`Echo`]: the words back, or why there are none.
struct Repeats;

impl Serves for Repeats {
    type Route = Echo;
    type Error = Refusal;

    fn serve(&self, ask: Said) -> Result<Said, Refusal> {
        match ask.words.is_empty() {
            true => Err(Refusal::new("nothing to repeat")),
            false => Ok(ask),
        }
    }
}

impl Repeats {
    /// The daemon's reply to `ask` from a peer.
    fn reply<Q: Serialize>(ask: Q) -> Reply<Said> {
        let caller = Caller {
            pid: 1,
            pid_version: 1,
        };
        let ask = to_raw_value(&ask).expect("the ask as JSON");
        match Repeats.handle(&caller, Echo::NAME, &ask) {
            Reply::Answer(answer) => Reply::Answer(
                serde_json::from_str(answer.get()).expect("the route's answer"),
            ),
            Reply::Refused(reason) => Reply::Refused(reason),
        }
    }
}

#[test]
fn an_answer_in_its_route_s_types_is_served_as_that_route() {
    assert_eq!(Repeats.routes(), [Echo::NAME]);
    assert_eq!(Repeats::reply(said("hello")), Reply::Answer(said("hello")));
    assert_eq!(
        Repeats::reply(said("")),
        Reply::Refused("nothing to repeat".to_owned())
    );
}

#[test]
fn an_ask_of_another_shape_is_refused_by_the_route_s_name() {
    let reply = Repeats::reply(Count { count: 3 });
    assert!(
        matches!(&reply, Reply::Refused(reason) if reason.starts_with("no test.echo ask: ")),
        "{reply:?}"
    );
}

#[test]
fn a_route_is_asked_in_one_line_and_its_answer_read_back() {
    let fake = Fake::new();
    let (server, heard) = fake.reply(&Reply::Answer(said("hi back")));
    let answer = ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect("an answer");
    assert_eq!(answer, said("hi back"));
    let request = heard.recv().expect("the request");
    assert_eq!(
        request.find('\n'),
        Some(request.len() - 1),
        "one line: {request:?}"
    );
    let parsed: Request<Said> = serde_json::from_str(&request).expect("a request");
    assert_eq!(
        parsed,
        Request {
            route: Echo::NAME.to_owned(),
            ask: said("hi")
        }
    );
    server.join().expect("the server ran");
}

#[test]
fn the_daemon_s_refusal_reaches_the_member_as_its_reason() {
    let fake = Fake::new();
    let (server, _heard) =
        fake.reply(&Reply::<Said>::Refused("no route test.echo".to_owned()));
    let refused = ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect_err("refused");
    assert!(
        matches!(&refused, Unanswered::Refused(reason) if reason == "no route test.echo"),
        "{refused:?}"
    );
    assert_eq!(Refusal::from(refused).to_string(), "no route test.echo");
    server.join().expect("the server ran");
}

#[test]
fn a_reply_is_one_line_and_what_follows_it_is_not_read() {
    let fake = Fake::new();
    let (server, _heard) = fake.answer(
        Fake::line(&Reply::Answer(said("first")))
            + &Fake::line(&Reply::Answer(said("second"))),
    );
    assert_eq!(
        ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect("an answer"),
        said("first")
    );
    server.join().expect("the server ran");
}

#[test]
fn no_socket_is_a_daemon_not_running() {
    let fake = Fake::new();
    let unanswered =
        ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect_err("no daemon");
    assert!(
        matches!(unanswered, Unanswered::NotRunning),
        "{unanswered:?}"
    );
    assert_eq!(
        Refusal::from(unanswered).to_string(),
        "co daemon not answering"
    );
}

/// Break: poll with no timeout, and the ask waits until the server lets go by itself; or take a deadline after the
/// whole ask as one before it, and the member is told the daemon never acted when it may have.
#[test]
fn a_daemon_that_never_answers_the_whole_ask_is_late() {
    let fake = Fake::new();
    let (release, released) = mpsc::channel::<()>();
    let server = fake.serve(move |stream| {
        let told = released.recv_timeout(LONG).is_ok();
        drop(stream);
        told
    });
    let started = Instant::now();
    let unanswered =
        ask::<Echo>(&fake.socket(), &said("hi"), LATE).expect_err("no answer");
    let took = started.elapsed();
    release.send(()).ok();
    assert!(
        server.join().expect("the server ran"),
        "the ask ended first"
    );
    assert!(
        matches!(unanswered, Unanswered::Late(deadline) if deadline == LATE),
        "{unanswered:?}"
    );
    assert!(took >= LATE, "{took:?}");
}

/// Break: poll with the whole deadline before each read rather than the time left, and the dripped reply arrives
/// after some 10 s and answers.
#[test]
fn a_reply_dripped_past_the_deadline_runs_it_out() {
    let fake = Fake::new();
    let server = fake.serve(|stream| {
        let mut line = String::new();
        BufReader::new(&stream)
            .read_line(&mut line)
            .expect("a request line");
        for byte in Fake::line(&Reply::Answer(said(&"x".repeat(75)))).bytes() {
            if (&stream).write_all(&[byte]).is_err() {
                return;
            }
            #[expect(clippy::disallowed_methods, reason = "the daemon drips its reply")]
            thread::sleep(Duration::from_millis(100));
        }
    });
    let unanswered =
        ask::<Echo>(&fake.socket(), &said("hi"), LATE).expect_err("no answer in time");
    assert!(matches!(unanswered, Unanswered::Late(_)), "{unanswered:?}");
    server.join().expect("the server ran");
}

/// Break: write the request under the socket's write timeout, set once to the time left, and each slow read of the
/// daemon restarts it: the ask finishes after some 14 s. Or take a deadline before the whole ask as one after it, and
/// the member is told the daemon may have acted on an ask it never took whole.
#[test]
fn a_daemon_that_takes_the_ask_slowly_runs_out_the_deadline() {
    let fake = Fake::new();
    let server = fake.serve(|stream| {
        let (mut piece, mut taken) = ([0; 4096], 0);
        while let Ok(read @ 1..) = (&stream).read(&mut piece) {
            taken += read;
            #[expect(
                clippy::disallowed_methods,
                reason = "the daemon takes the ask slowly"
            )]
            thread::sleep(Duration::from_millis(50));
        }
        taken
    });
    let long = "x".repeat(1 << 20);
    let unanswered =
        ask::<Echo>(&fake.socket(), &said(&long), SHORT).expect_err("no answer in time");
    assert!(
        matches!(unanswered, Unanswered::Deadline(_)),
        "{unanswered:?}"
    );
    let taken = server.join().expect("the server ran");
    assert!(taken < long.len(), "{taken} bytes");
}

/// Break: take an end after the whole ask as a daemon not running, and the member is told the daemon never acted
/// when it may have.
#[test]
fn a_daemon_that_closes_after_the_whole_ask_without_a_word_lost_it() {
    let fake = Fake::new();
    let server = fake.serve(|stream| {
        let mut request = String::new();
        BufReader::new(&stream)
            .read_line(&mut request)
            .expect("a request line");
    });
    let unanswered =
        ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect_err("no answer");
    assert!(matches!(unanswered, Unanswered::Lost), "{unanswered:?}");
    server.join().expect("the server ran");
}

/// Break: count a write the daemon closed on as sent, and the member is told the daemon may have acted on an ask it
/// never took whole.
#[test]
fn a_daemon_that_closes_before_taking_the_whole_ask_is_not_running() {
    let fake = Fake::new();
    let server = fake.serve(|stream| {
        let mut taken = [0; 4096];
        (&stream).read_exact(&mut taken).expect("the ask's start");
    });
    let unanswered = ask::<Echo>(&fake.socket(), &said(&"x".repeat(1 << 20)), LONG)
        .expect_err("no answer");
    assert!(
        matches!(unanswered, Unanswered::NotRunning),
        "{unanswered:?}"
    );
    server.join().expect("the server ran");
}

/// Break: treat a write the daemon closed on as a daemon gone, and the member never reads its refusal; on macOS the
/// write racing the close fails "not connected" in some 1 run of 40, which a break of that error alone shows.
#[test]
fn a_daemon_that_refuses_before_reading_the_whole_ask_is_heard() {
    let fake = Fake::new();
    let server = fake.serve(|stream| {
        let mut taken = [0; 4096];
        (&stream).read_exact(&mut taken).expect("the ask's start");
        (&stream)
            .write_all(
                Fake::line(&Reply::<Said>::Refused("the ask is too long".to_owned()))
                    .as_bytes(),
            )
            .expect("the refusal is written");
    });
    let refused = ask::<Echo>(&fake.socket(), &said(&"x".repeat(1 << 20)), LONG)
        .expect_err("refused");
    assert!(
        matches!(&refused, Unanswered::Refused(reason) if reason == "the ask is too long"),
        "{refused:?}"
    );
    server.join().expect("the server ran");
}

/// Break: poll for the whole time left, and macOS refuses a timeout past some 24.8 days: the ask ends at once as no
/// daemon answering.
#[test]
fn a_deadline_longer_than_one_poll_holds_waits_for_the_answer() {
    let fake = Fake::new();
    let (server, _heard) = fake.reply(&Reply::Answer(said("in time")));
    assert_eq!(
        ask::<Echo>(
            &fake.socket(),
            &said("hi"),
            Duration::from_secs(30 * 24 * 60 * 60)
        )
        .expect("an answer"),
        said("in time")
    );
    server.join().expect("the server ran");
}

/// Break: add the deadline to the clock unchecked, and the ask panics on the overflow.
#[test]
fn a_deadline_past_the_clock_s_range_waits_for_the_answer() {
    let fake = Fake::new();
    let (server, _heard) = fake.reply(&Reply::Answer(said("late")));
    assert_eq!(
        ask::<Echo>(&fake.socket(), &said("hi"), Duration::MAX).expect("an answer"),
        said("late")
    );
    server.join().expect("the server ran");
}

#[test]
fn a_reply_that_is_no_json_is_garbled() {
    let fake = Fake::new();
    let (server, _heard) = fake.answer("not json\n".to_owned());
    let unanswered = ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect_err("garbled");
    assert!(
        matches!(unanswered, Unanswered::Garbled(_)),
        "{unanswered:?}"
    );
    server.join().expect("the server ran");
}

#[test]
fn a_reply_of_another_route_s_answer_is_garbled() {
    let fake = Fake::new();
    let (server, _heard) = fake.reply(&Reply::Answer(Count { count: 3 }));
    let unanswered = ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect_err("garbled");
    assert!(
        matches!(unanswered, Unanswered::Garbled(_)),
        "{unanswered:?}"
    );
    server.join().expect("the server ran");
}

/// Break: take a reply cut short as one that does not parse, and the member is told nothing of an ask the daemon
/// may have acted on.
#[test]
fn a_daemon_that_closes_partway_through_its_reply_lost_it() {
    let fake = Fake::new();
    let whole = Fake::line(&Reply::Answer(said("cut short")));
    let (server, _heard) = fake.answer(whole[..whole.len() - 4].to_owned());
    let unanswered =
        ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect_err("cut short");
    assert!(matches!(unanswered, Unanswered::Lost), "{unanswered:?}");
    server.join().expect("the server ran");
}

#[test]
fn a_socket_path_longer_than_an_address_holds_is_refused_with_its_length() {
    let path = PathBuf::from(format!("/tmp/{}", "x".repeat(SOCKET_PATH_MAX)));
    let refused = Socket::at(path.clone()).expect_err("too long");
    assert!(
        matches!(&refused, NoSocket::TooLong { len, .. } if *len == SOCKET_PATH_MAX + 5),
        "{refused:?}"
    );
    assert_eq!(
        Refusal::from(refused).to_string(),
        format!(
            "the co daemon's socket {} is {} bytes long; a socket address holds {SOCKET_PATH_MAX}",
            path.display(),
            SOCKET_PATH_MAX + 5
        )
    );
    let longest = PathBuf::from(format!("/{}", "x".repeat(SOCKET_PATH_MAX - 1)));
    assert_eq!(Socket::at(longest.clone()).expect("fits").path(), longest);
}

/// Two versions of `co` may run beside each other while one replaces the other. Break: leave no link, and the older one takes
/// its locks where the newer one never looks.
#[test]
fn the_locks_of_acts_move_with_what_is_in_them_and_are_found_at_both_places() {
    let id: StoreId = ID.parse().expect("an id");
    let folder = TempDir::new().expect("a home");
    let home = Home::at(folder.path());
    let before = home.state_dir(&id).join("acts");
    fs::create_dir_all(&before).expect("the older folder");
    fs::write(before.join("held"), "").expect("a lock");

    let locks = home.act_locks(&id).expect("they move");
    assert_eq!(home.act_locks(&id).expect("they stand"), locks);

    assert!(locks.starts_with(home.acts_dir(&id)));
    assert!(locks.join("held").exists());
    fs::create_dir_all(&before).expect("the older one lays its folder at each lock");
    fs::write(before.join("later"), "").expect("a lock of the older one");
    assert!(locks.join("later").exists());
}

/// Breaks: lay the link only as the folder moves; take the link for the older folder, and it moves to name itself; or fail
/// where the daemon's folder is kept from the command.
#[test]
fn the_locks_of_acts_are_found_at_both_places_whatever_was_cut_off_or_cleared() {
    let id: StoreId = ID.parse().expect("an id");
    let folder = TempDir::new().expect("a home");
    let home = Home::at(folder.path());
    let state = home.state_dir(&id);
    let before = state.join("acts");
    let stand = |case: &str| {
        let locks = home.act_locks(&id).expect(case);
        fs::write(locks.join(case), "").expect(case);
        assert!(before.join(case).exists(), "{case}");
    };

    home.act_locks(&id).expect("no daemon ran yet");
    fs::create_dir_all(&state).expect("the daemon's folder");
    stand("no older folder");
    fs::remove_file(&before).expect("the link");
    stand("moved without its link");
    fs::remove_dir_all(home.acts_dir(&id)).expect("the locks");
    stand("cleared by hand");

    fs::remove_file(&before).expect("the link");
    let with = |mode| fs::set_permissions(&state, Permissions::from_mode(mode));
    with(0o500).expect("kept");
    let kept = home.act_locks(&id);
    with(0o700).expect("free");
    kept.expect("a command that may not write there has its lock");
}

#[test]
fn a_store_s_socket_and_state_sit_under_the_home_by_its_id() {
    let id: StoreId = ID.parse().expect("an id");
    let home = Home::at("/Users/someone");
    assert_eq!(
        home.daemon_socket(&id),
        PathBuf::from(format!("/Users/someone/.cache/co/{ID}/co.sock"))
    );
    assert_eq!(
        home.state_dir(&id),
        PathBuf::from(format!("/Users/someone/.local/state/co/{ID}"))
    );
    assert_eq!(
        home.acts_dir(&id),
        PathBuf::from(format!("/Users/someone/.local/state/co/acts/{ID}")),
        "a command that merges writes there, and nothing below the daemon's own"
    );
    let own = home.daemon_socket(&id).as_os_str().len() - "/Users/someone".len();
    assert!(
        own < SOCKET_PATH_MAX - 40,
        "the socket's own part, {own} bytes, leaves a home 40"
    );
}

/// Break: build the company's socket under `Home::of_env()`, and the child, whose HOME is elsewhere, asks a socket
/// there.
#[test]
fn a_command_s_home_moves_no_company_daemon_socket() {
    let id: StoreId = ID.parse().expect("an id");
    if std::env::var_os("CO_DAEMON_TEST_HOME").is_some() {
        let socket = Socket::of(&id, StoreKind::Company).expect("a socket");
        assert!(
            !socket.path().starts_with("/tmp/elsewhere"),
            "{}",
            socket.path().display()
        );
        assert_eq!(
            socket.path(),
            Home::of_user().expect("a home").daemon_socket(&id)
        );
        return;
    }
    let status = Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "a_command_s_home_moves_no_company_daemon_socket",
            "--quiet",
        ])
        .env("HOME", "/tmp/elsewhere")
        .env("CO_DAEMON_TEST_HOME", "1")
        .status()
        .expect("the child runs");
    assert!(status.success(), "the child's socket followed HOME");
}

/// A copy's daemon is under the home the command naming the copy runs with. Break: a copy's socket under the user
/// database's home.
#[test]
fn a_copy_s_daemon_socket_is_under_the_home_its_command_names() {
    let id: StoreId = ID.parse().expect("an id");
    let socket =
        Socket::of(&id, StoreKind::Copy(&Home::at("/tmp/elsewhere"))).expect("a socket");
    assert_eq!(
        socket.path(),
        PathBuf::from(format!("/tmp/elsewhere/.cache/co/{ID}/co.sock"))
    );
}

#[test]
fn a_store_id_is_32_lowercase_hex_digits() {
    let id: StoreId = ID.parse().expect("an id");
    assert_eq!(id.to_string(), ID);
    assert_eq!(id.as_str(), ID);
    for bad in [
        &ID[1..],
        &format!("{ID}0"),
        &ID.to_uppercase(),
        &format!("{}g", &ID[1..]),
        "",
    ] {
        let refused = bad.parse::<StoreId>().expect_err(bad);
        assert_eq!(
            refused.to_string(),
            format!("a store id is 32 lowercase hex digits, not {bad:?}")
        );
    }
}

/// Break: hash the store's path as named rather than its real path, and a link to the store gets another id.
#[test]
fn a_store_s_id_is_its_real_path_s() {
    let tasks = TempDir::new().expect("a folder");
    let id = StoreId::of(tasks.path()).expect("an id");
    assert_eq!(
        id.as_str().parse::<StoreId>().expect("its digits parse"),
        id
    );
    let links = TempDir::new().expect("a folder");
    let link = links.path().join("tasks");
    std::os::unix::fs::symlink(tasks.path(), &link).expect("a link");
    assert_eq!(
        StoreId::of(&link).expect("an id"),
        id,
        "a link names the same store"
    );
    assert_eq!(
        StoreId::of(&tasks.path().join(".")).expect("an id"),
        id,
        "so does a dot"
    );
    let copy = TempDir::new().expect("another folder");
    assert_ne!(
        StoreId::of(copy.path()).expect("an id"),
        id,
        "a copy elsewhere is another store"
    );
}

#[test]
fn a_store_with_no_real_path_has_no_id() {
    let tasks = TempDir::new().expect("a folder");
    let gone = tasks.path().join("gone");
    let no = StoreId::of(&gone).expect_err("no folder");
    assert_eq!(no.path, gone);
    let refused = Refusal::from(no).to_string();
    assert!(
        refused.starts_with(&format!("the store {} has no real path: ", gone.display())),
        "{refused}"
    );
}

#[test]
fn a_request_carries_its_build_and_deadline_and_a_line_without_them_reads() {
    let stamped = Stamped {
        request: Request {
            route: Echo::NAME.to_owned(),
            ask: said("hi"),
        },
        build: Some("a1".to_owned()),
        deadline: Some(Duration::from_millis(1500)),
    };
    let line = serde_json::to_string(&stamped).expect("a line");
    assert_eq!(
        serde_json::from_str::<Stamped<Said>>(&line).expect("read back"),
        stamped
    );
    assert_eq!(
        serde_json::from_str::<Stamp>(&line).expect("its stamp"),
        Stamp {
            build: Some("a1".to_owned()),
            deadline: Some(Duration::from_millis(1500)),
        }
    );
    let plain = serde_json::to_string(&stamped.request).expect("a line");
    assert_eq!(
        serde_json::from_str::<Stamp>(&plain).expect("a plain stamp"),
        Stamp::default()
    );
}

/// Break: `Socket::ask_line` stamps no deadline; the daemon cannot tell an answer its caller gave up on.
#[test]
fn a_call_sends_the_deadline_its_caller_waits() {
    let fake = Fake::new();
    let (server, heard) = fake.reply(&Reply::Answer(said("hi back")));
    ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect("an answer");
    let request = heard.recv().expect("the request");
    let stamp: Stamp = serde_json::from_str(&request).expect("its stamp");
    assert_eq!(stamp.deadline, Some(LONG));
    server.join().expect("the server ran");
}

#[test]
fn a_line_of_another_build_is_refused_even_when_its_request_does_not_parse() {
    let line = r#"{"route":7,"ask":{"shape":"of a later build"},"build":"a1"}"#;
    assert!(serde_json::from_str::<Request<Said>>(line).is_err());
    let stamp: Stamp = serde_json::from_str(line).expect("the stamp reads apart");
    let refused = stamp
        .check(Some("b2"))
        .expect_err("another build")
        .to_string();
    assert!(
        refused.contains("is build a1 and co daemon is build b2"),
        "{refused}"
    );
    assert!(
        refused.contains(
            "if this command started before the last `co update`, run it again"
        ),
        "{refused}"
    );
    assert!(
        refused.contains(&format!("{LAUNCHD_PREFIX}.daemon"))
            && refused.contains(&format!("{LAUNCHD_PREFIX}.harness.<member>")),
        "{refused}"
    );
}

#[test]
fn one_tree_or_a_missing_id_on_either_side_is_answered() {
    let of = |build: Option<&str>| Stamp {
        build: build.map(str::to_owned),
        deadline: None,
    };
    for (client, daemon) in [
        (Some("a1"), Some("a1")),
        (None, Some("a1")),
        (Some("a1"), None),
        (None, None),
    ] {
        assert_eq!(of(client).check(daemon), Ok(()), "{client:?} {daemon:?}");
    }
}

/// Break: `Socket::restart` none; the ask finds no daemon and refuses at once.
#[test]
fn a_daemon_that_binds_after_the_ask_found_none_answers_it() {
    let fake = Fake::new();
    fake.stopped();
    let path = fake.path.clone();
    let server = thread::spawn(move || {
        #[expect(clippy::disallowed_methods, reason = "the daemon stays down a while")]
        thread::sleep(START);
        let listener = Played::bind(&path);
        let (stream, request) = Played::hear(&listener);
        (&stream)
            .write_all(Fake::line(&Reply::Answer(said("back"))).as_bytes())
            .expect("the reply is written");
        request
    });
    let answer = ask::<Echo>(&fake.socket().restarting_within(LONG), &said("hi"), LONG)
        .expect("an answer");
    assert_eq!(answer, said("back"));
    let request: Request<Said> =
        serde_json::from_str(&server.join().expect("the server ran")).expect("a request");
    assert_eq!(request.ask, said("hi"));
}

/// Break: `Look::WRITES` true; the cut ask refuses as lost.
#[test]
fn a_route_that_writes_nothing_cut_after_its_ask_is_asked_again_once_the_daemon_is_back()
{
    let fake = Fake::new();
    let first = Played::bind(&fake.path);
    let path = fake.path.clone();
    let server = thread::spawn(move || {
        let (cut, one) = Played::hear(&first);
        drop((cut, first));
        #[expect(clippy::disallowed_methods, reason = "the daemon stays down a while")]
        thread::sleep(START);
        let second = Played::bind(&path);
        let (stream, two) = Played::hear(&second);
        (&stream)
            .write_all(Fake::line(&Reply::Answer(said("back"))).as_bytes())
            .expect("the reply is written");
        [one, two]
    });
    let answer = ask::<Look>(&fake.socket().restarting_within(LONG), &said("hi"), LONG)
        .expect("an answer");
    assert_eq!(answer, said("back"));
    let asked = server.join().expect("the server ran");
    let routes: Vec<String> = asked
        .iter()
        .map(|line| {
            serde_json::from_str::<Request<Said>>(line)
                .expect("a request")
                .route
        })
        .collect();
    assert_eq!(routes, [Look::NAME, Look::NAME]);
}

/// Break: `Socket::restart` watches for `RESTART` rather than the socket's own window; the ask waits a minute.
#[test]
fn a_daemon_not_back_within_its_restart_is_not_running() {
    let fake = Fake::new();
    fake.stopped();
    assert!(fake.path.exists(), "the socket file stays");
    let started = Instant::now();
    let unanswered =
        ask::<Echo>(&fake.socket(), &said("hi"), LONG).expect_err("no daemon");
    let took = started.elapsed();
    assert!(
        matches!(unanswered, Unanswered::NotRunning),
        "{unanswered:?}"
    );
    assert!((SHORT..LONG).contains(&took), "{took:?}");
}

/// A copy's daemon that ended leaves its socket's file, and no launchd job starts it again. Break: a copy's socket with
/// the company's restart window; each command over the copy waits a minute.
#[test]
fn a_copy_whose_daemon_ended_is_not_running_at_once() {
    let home = tempfile::Builder::new()
        .prefix("co-")
        .tempdir_in("/tmp")
        .expect("a short home");
    let id: StoreId = ID.parse().expect("an id");
    let socket =
        Socket::of(&id, StoreKind::Copy(&Home::at(home.path()))).expect("a socket");
    fs::create_dir_all(socket.path().parent().expect("the socket's folder"))
        .expect("the folder is made");
    Played::ended(socket.path());
    let started = Instant::now();
    let unanswered = ask::<Echo>(&socket, &said("hi"), LONG).expect_err("no daemon");
    let took = started.elapsed();
    assert!(
        matches!(unanswered, Unanswered::NotRunning),
        "{unanswered:?}"
    );
    assert!(took < LONG, "{took:?}");
}

/// Break: `Socket::restart` makes the folder before it watches it; a machine whose daemon never ran waits a minute
/// before each command.
#[test]
fn a_socket_whose_folder_no_daemon_made_is_not_running_at_once() {
    let fake = Fake::new();
    let never = Socket::at(fake.path.with_file_name("never").join("d.sock"))
        .expect("a short path");
    let started = Instant::now();
    let unanswered = ask::<Echo>(&never, &said("hi"), LONG).expect_err("no daemon");
    assert!(
        matches!(unanswered, Unanswered::NotRunning),
        "{unanswered:?}"
    );
    let took = started.elapsed();
    assert!(took < LONG, "{took:?}");
}

/// How long a call waits for a daemon that never starts: past its silence, with room for a loaded machine.
const WAIT: Duration = SILENT.saturating_add(Duration::from_secs(1));

/// A call that waits for a daemon to start says so after a few seconds, and once. Break: wait without a word, as a
/// newcomer's first command did for a minute; or say it at each wake.
#[test]
fn a_call_that_waits_for_a_daemon_says_so_within_seconds() {
    if std::env::var_os("CO_DAEMON_TEST_WAIT").is_some() {
        let fake = Fake::new();
        fake.stopped();
        let socket = fake.socket().restarting_within(WAIT);
        let unanswered = ask::<Echo>(&socket, &said("hi"), LONG).expect_err("no daemon");
        assert!(
            matches!(unanswered, Unanswered::NotRunning),
            "{unanswered:?}"
        );
        return;
    }
    let started = Instant::now();
    let ran = Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "a_call_that_waits_for_a_daemon_says_so_within_seconds",
            "--quiet",
        ])
        .env("CO_DAEMON_TEST_WAIT", "1")
        .output()
        .expect("the child runs");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stdout)
    );
    assert!(started.elapsed() >= WAIT, "{:?}", started.elapsed());
    let said = String::from_utf8(ran.stderr).expect("words");
    assert_eq!(
        said.matches("co: no co daemon answers in ").count(),
        1,
        "{said}"
    );
    assert!(
        said.contains(" s more for one to start. If none runs, start it"),
        "{said}"
    );
}
