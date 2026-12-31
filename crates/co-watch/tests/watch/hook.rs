//! `co webhook`: deliveries sent over TCP to a listener on an ephemeral port, signed with a secret written to a
//! temp folder, handed to a daemon that records each event it takes.

use co_fixtures::github::APP_LOGIN;
use std::{
    fs::{
        self,
        Permissions,
    },
    io::{
        ErrorKind,
        Read,
        Write,
    },
    net::{
        SocketAddr,
        TcpListener,
        TcpStream,
    },
    os::unix::fs::{
        PermissionsExt,
        symlink,
    },
    path::PathBuf,
    process::Command,
    sync::{
        Arc,
        Condvar,
        Mutex,
        atomic::{
            AtomicBool,
            Ordering,
        },
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::daemon::{
    Caller,
    Daemon,
    Handler,
    Reply,
    Route,
    Unanswered,
};
use co_fixtures::crowded::{
    At,
    Crowded,
};
use co_github::PostId;
use co_watch::{
    event::{
        By,
        GitHubEvent,
        GitHubRoute,
        MissedRoute,
        OutsidePost,
        PrChange,
    },
    hook::{
        Arrivals,
        BODIES,
        BODY_MAX,
        CONNECTIONS,
        Deadlines,
        Kind,
        Listener,
        Secret,
        SecretError,
        Status,
    },
    prs::Hears,
};
use hmac::{
    Hmac,
    KeyInit,
    Mac,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use sha2::Sha256;
use tempfile::TempDir;

/// The secret the suite's listener holds.
const KEY: &str = "5c1f0e3a9b7d24681ace0f9e8d7c6b5a49382716051f2e3d4c5b6a7980a1b2c3";
/// A secret GitHub was never given.
const OTHER_KEY: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";
const DELIVERY: &str = "72d3162e-cc78-11e3-81ab-4c9367dc0958";
const PULL_REQUEST: &str = include_str!("fixtures/hook/pull_request.json");
const CHECK_SUITE: &str = include_str!("fixtures/hook/check_suite.json");
const PING: &str = include_str!("fixtures/hook/ping.json");
/// How long a test lets the listener read heads it sent, where nothing announces the read.
const HEADS_READ: Duration = Duration::from_millis(500);
/// How long a test lets a redelivery reach the wait for the first one's hand-off, where nothing announces it.
const WAITING: Duration = Duration::from_millis(500);
/// How long a client waits for an answer, past the listener's own deadline, so a listener that never answers fails
/// the test.
const UNANSWERED: Duration = Duration::from_secs(30);

/// The daemon's side: each event it took, how often it was told of missed deliveries, whether it is down or refuses its
/// next ask, and the hold its first ask can wait in.
#[derive(Clone, Default)]
struct Taken {
    events: Arc<Mutex<Vec<GitHubEvent>>>,
    missed: Arc<Misses>,
    down: Arc<AtomicBool>,
    refuse_next: Arc<AtomicBool>,
    hold: Arc<Hold>,
}

/// How often the daemon was told of missed deliveries, and the signal of each.
#[derive(Default)]
struct Misses {
    told: Mutex<usize>,
    came: Condvar,
}

impl Misses {
    /// Returns once the daemon was told `times` times.
    fn wait(&self, times: usize) {
        let told = self.told.lock().unwrap();
        let (told, _) = self
            .came
            .wait_timeout_while(told, UNANSWERED, |told| *told < times)
            .unwrap();
        assert!(*told >= times, "{told}");
    }
}

/// Keeps one ask in flight while the test sends more: while closed, the first ask to arrive waits in it.
#[derive(Default)]
struct Hold {
    state: Mutex<Held>,
    changed: Condvar,
}

/// Whether the hold is closed, and whether an ask waits in it.
#[derive(Default)]
struct Held {
    closed: bool,
    waiting: bool,
}

impl Hold {
    fn close(&self) {
        self.state.lock().unwrap().closed = true;
    }

    /// Waits while the hold is closed and no other ask waits in it.
    fn pass(&self) {
        let mut held = self.state.lock().unwrap();
        if !held.closed || held.waiting {
            return;
        }
        held.waiting = true;
        self.changed.notify_all();
        while held.closed {
            held = self.changed.wait(held).unwrap();
        }
    }

    /// Returns once an ask waits in the hold.
    fn entered(&self) {
        let mut held = self.state.lock().unwrap();
        while !held.waiting {
            held = self.changed.wait(held).unwrap();
        }
    }

    /// Lets the waiting ask go on.
    fn open(&self) {
        self.state.lock().unwrap().closed = false;
        self.changed.notify_all();
    }
}

impl Daemon for Taken {
    /// The trait carries the ask and the reply as JSON lines, so the event is read back into its type here.
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        if route == MissedRoute::NAME {
            *self.missed.told.lock().unwrap() += 1;
            self.missed.came.notify_all();
            return Ok(to_raw_value(&Reply::Answer(())).unwrap());
        }
        assert_eq!(route, "watch.github");
        self.hold.pass();
        if self.down.load(Ordering::SeqCst)
            || self.refuse_next.swap(false, Ordering::SeqCst)
        {
            return Err(Unanswered::NotRunning);
        }
        self.events
            .lock()
            .unwrap()
            .push(serde_json::from_str(ask.get()).unwrap());
        Ok(to_raw_value(&Reply::Answer(())).unwrap())
    }
}

/// A listener on an ephemeral port of 127.0.0.1 and the daemon it hands events to.
#[derive(Clone)]
struct Hook {
    addr: SocketAddr,
    taken: Taken,
}

/// A temp folder holding a secret's file.
trait SecretFile {
    /// Writes `bytes` as the secret's file, of `mode`.
    fn secret(&self, bytes: &[u8], mode: u32) -> PathBuf;
}

impl SecretFile for TempDir {
    fn secret(&self, bytes: &[u8], mode: u32) -> PathBuf {
        let path = self.path().join("github-webhook-secret");
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
        path
    }
}

impl Hook {
    /// Starts a listener holding [`KEY`]; its thread serves until the suite exits.
    fn start() -> Hook {
        Hook::within(Deadlines::default())
    }

    /// A listener as [`Hook::start`], whose connections have until `deadlines`.
    fn within(deadlines: Deadlines) -> Hook {
        let secrets = tempfile::tempdir().unwrap();
        let secret = Secret::read(&secrets.secret(KEY.as_bytes(), 0o600)).unwrap();
        drop(secrets);
        let taken = Taken::default();
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = tcp.local_addr().unwrap();
        let listener = Listener::new(secret, taken.clone(), deadlines);
        thread::spawn(move || listener.serve(&tcp));
        Hook { addr, taken }
    }

    /// Sends `request` whole and reads the answer to its end.
    fn send(&self, request: &[u8]) -> String {
        let mut stream = TcpStream::connect(self.addr).unwrap();
        stream.set_read_timeout(Some(UNANSWERED)).unwrap();
        stream.write_all(request).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    /// A delivery of `kind` with `body`, signed with [`KEY`], to `/github`.
    fn deliver(&self, kind: &str, body: &str) -> String {
        self.send(Sent::github(kind, body).request().as_bytes())
    }

    /// The events the daemon took.
    fn taken(&self) -> Vec<GitHubEvent> {
        self.taken.events.lock().unwrap().clone()
    }
}

/// One delivery as the suite sends it: its path, kind, id and body, and the key that signs it.
struct Sent<'a> {
    path: &'a str,
    kind: &'a str,
    delivery: &'a str,
    body: &'a str,
    key: &'a str,
}

impl<'a> Sent<'a> {
    /// A delivery of `kind` with `body`, id [`DELIVERY`], to `/github`, signed with [`KEY`].
    fn github(kind: &'a str, body: &'a str) -> Sent<'a> {
        Sent {
            path: "/github",
            kind,
            delivery: DELIVERY,
            body,
            key: KEY,
        }
    }

    /// `sha256=` and the HMAC-SHA256 of the body keyed with the key, as GitHub signs.
    fn signature(&self) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.key.as_bytes()).unwrap();
        mac.update(self.body.as_bytes());
        format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
    }

    /// The whole POST.
    fn request(&self) -> String {
        format!(
            "POST {} HTTP/1.1\r\nHost: ai.example.ts.net\r\nContent-Type: application/json\r\n\
             X-GitHub-Event: {}\r\nX-GitHub-Delivery: {}\r\nX-Hub-Signature-256: {}\r\n\
             Content-Length: {}\r\n\r\n{}",
            self.path,
            self.kind,
            self.delivery,
            self.signature(),
            self.body.len(),
            self.body
        )
    }
}

#[test]
fn a_signed_delivery_reaches_the_daemon_as_its_kind_repo_number_and_head() {
    let hook = Hook::start();

    assert_eq!(
        hook.deliver("pull_request", PULL_REQUEST),
        Status::Accepted.answer()
    );

    let taken = hook.taken();
    assert_eq!(taken.len(), 1);
    let event = &taken[0];
    assert_eq!(
        event.delivery.as_ref().map(ToString::to_string).as_deref(),
        Some(DELIVERY)
    );
    assert_eq!(event.kind, Kind::PullRequest);
    assert_eq!(event.repo.as_str(), "ada/company");
    assert_eq!(event.number, Some(67));
    let base = event.base.as_ref().expect("what it merges into");
    assert_eq!(
        (base.branch.as_str(), base.tip.as_str()),
        ("main", "5bd3dd7ef4d3042d9befce18ff7bb417f0f84dd4")
    );
    assert_eq!(event.draft, Some(true));
    assert_eq!(
        event.head.as_ref().map(ToString::to_string).as_deref(),
        Some("fc6977918744db647f795427d83340b4bfc294fa")
    );
}

#[test]
fn a_check_suite_names_its_commit_and_its_one_pull_request() {
    let hook = Hook::start();

    assert_eq!(
        hook.deliver("check_suite", CHECK_SUITE),
        Status::Accepted.answer()
    );

    let taken = hook.taken();
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].kind, Kind::CheckSuite);
    assert_eq!(taken[0].number, Some(62));
    assert_eq!(
        taken[0].head.as_ref().map(ToString::to_string).as_deref(),
        Some("2688d8a0328d986d3391677e5d50014e0e3b2ef8")
    );
}

/// A suite's or a run's end is news of CI, and so is a check's as it fails, minutes before its suite may end; nothing
/// else of theirs is. Break: leave `action` unread, and each start of a job reads the checks.
#[test]
fn ci_goes_on_until_a_suite_or_a_run_ends_or_a_check_fails() {
    for (kind, action, conclusion, going) in [
        ("check_suite", "completed", r#""success""#, false),
        ("check_suite", "requested", "null", true),
        ("workflow_run", "completed", r#""success""#, false),
        ("workflow_run", "in_progress", "null", true),
        ("check_run", "completed", r#""failure""#, false),
        ("check_run", "completed", r#""success""#, true),
        ("check_run", "created", "null", true),
    ] {
        let body = CHECK_SUITE
            .replacen("completed", action, 1)
            .replace(r#""check_suite""#, &format!(r#""{kind}""#))
            .replace(
                r#""conclusion": "failure""#,
                &format!(r#""conclusion": {conclusion}"#),
            );
        let hook = Hook::start();
        assert_eq!(hook.deliver(kind, &body), Status::Accepted.answer());
        let taken = hook.taken();
        assert_eq!(
            taken.iter().map(|event| event.going).collect::<Vec<_>>(),
            [going],
            "{kind} {action}"
        );
    }
}

/// Break: hand on the path as it stands, or with the branch behind it, or name no workflow, and each run of any reads
/// the deployments.
#[test]
fn a_run_names_the_file_of_its_workflow() {
    let run = CHECK_SUITE.replace(r#""check_suite""#, r#""workflow_run""#);
    let at = |path: &str| {
        let ended = r#""conclusion": "failure""#;
        run.replacen(ended, &format!(r#"{ended}, "path": "{path}""#), 1)
    };
    let (plain, on_branch) = (
        at(".github/workflows/ship.yml"),
        at(".github/workflows/ship.yml@a/b"),
    );
    for (kind, body, workflow) in [
        ("workflow_run", plain.as_str(), Some("ship.yml")),
        ("workflow_run", on_branch.as_str(), Some("ship.yml")),
        ("check_suite", CHECK_SUITE, None),
    ] {
        let hook = Hook::start();
        assert_eq!(hook.deliver(kind, body), Status::Accepted.answer());
        let taken: Vec<_> = hook
            .taken()
            .into_iter()
            .map(|event| event.workflow)
            .collect();
        assert_eq!(taken, [workflow.map(str::to_owned)], "{kind}");
    }
}

/// Break: name a tag as a branch, or hand on the ref as it stands.
#[test]
fn a_push_names_the_branch_it_moved() {
    for (moved, branch) in [
        ("refs/heads/main", Some("main")),
        ("refs/heads/a/b", Some("a/b")),
        ("refs/tags/v1", None),
    ] {
        let after = "a".repeat(40);
        let body = format!(
            r#"{{"ref": "{moved}", "after": "{after}", "repository": {{"full_name": "ada/company"}}}}"#
        );
        let hook = Hook::start();
        assert_eq!(hook.deliver("push", &body), Status::Accepted.answer());
        let taken: Vec<_> = hook.taken().into_iter().map(|event| event.branch).collect();
        assert_eq!(taken, [branch.map(str::to_owned)], "{moved}");
    }
}

/// Break: hand on the forty zeros that GitHub names for a deleted branch as its new commit, or drop the push.
#[test]
fn a_push_that_deletes_its_branch_brings_no_head() {
    let kept = "a".repeat(40);
    for (after, head) in [(&"0".repeat(40), None), (&kept, Some(kept.as_str()))] {
        let body = format!(
            r#"{{"ref": "refs/heads/oven", "after": "{after}", "repository": {{"full_name": "ada/company"}}}}"#
        );
        let hook = Hook::start();
        assert_eq!(hook.deliver("push", &body), Status::Accepted.answer());
        let taken = hook.taken();
        let [event] = taken.as_slice() else {
            panic!("one event: {taken:?}");
        };
        assert_eq!(event.branch.as_deref(), Some("oven"));
        assert_eq!(event.head.as_ref().map(|head| head.as_str()), head);
    }
}

/// Break: name no branch for a run, or one for a check.
#[test]
fn a_workflow_s_run_names_its_branch() {
    for (kind, named) in [("workflow_run", Some("main")), ("check_suite", None)] {
        let head = "a".repeat(40);
        let body = format!(
            r#"{{"action": "completed", "{kind}": {{"head_sha": "{head}", "head_branch": "main"}}, "repository": {{"full_name": "ada/company"}}}}"#
        );
        let hook = Hook::start();
        assert_eq!(hook.deliver(kind, &body), Status::Accepted.answer());
        let taken: Vec<_> = hook.taken().into_iter().map(|event| event.branch).collect();
        assert_eq!(taken, [named.map(str::to_owned)], "{kind}");
    }
}

/// Breaks: read a push as any other change, and the daemon asks GitHub for the state of the pull request at each; read another
/// title or base, or a draft made again, as a change aside, and what is kept of it stays wrong; or read each edit so.
#[test]
fn a_pull_request_s_event_says_what_it_did() {
    for (action, change) in [
        ("converted_to_draft", PrChange::Edited),
        (
            r#"edited", "changes": {"title": {"from": "a"}}, "a": ""#,
            PrChange::Edited,
        ),
        (
            r#"edited", "changes": {"base": {"ref": {"from": "a"}}}, "a": ""#,
            PrChange::Edited,
        ),
        (
            r#"edited", "changes": {"body": {"from": "a"}}, "a": ""#,
            PrChange::Aside,
        ),
        ("auto_merge_enabled", PrChange::Edited),
        ("auto_merge_disabled", PrChange::Edited),
        ("closed", PrChange::State),
        ("reopened", PrChange::State),
        ("synchronize", PrChange::Pushed),
        ("ready_for_review", PrChange::Ready),
        ("opened", PrChange::Aside),
        ("edited", PrChange::Aside),
        ("review_requested", PrChange::Aside),
    ] {
        let body = PULL_REQUEST.replacen(
            r#""action": "closed""#,
            &format!(r#""action": "{action}""#),
            1,
        );
        let hook = Hook::start();
        assert_eq!(
            hook.deliver("pull_request", &body),
            Status::Accepted.answer()
        );
        let taken: Vec<_> = hook.taken().iter().map(|event| event.change).collect();
        assert_eq!(taken, [Some(change)], "{action}");
    }
}

#[test]
fn an_unsigned_delivery_is_refused_with_a_bare_401() {
    let hook = Hook::start();
    let request = format!(
        "POST /github HTTP/1.1\r\nX-GitHub-Event: pull_request\r\nX-GitHub-Delivery: {DELIVERY}\r\n\
         Content-Length: {}\r\n\r\n{PULL_REQUEST}",
        PULL_REQUEST.len()
    );

    assert_eq!(hook.send(request.as_bytes()), Status::Unauthorized.answer());
    assert_eq!(hook.taken(), []);
}

#[test]
fn a_delivery_signed_with_another_secret_is_refused_with_a_bare_401() {
    let hook = Hook::start();

    let answer = hook.send(
        Sent {
            key: OTHER_KEY,
            ..Sent::github("pull_request", PULL_REQUEST)
        }
        .request()
        .as_bytes(),
    );

    assert_eq!(answer, Status::Unauthorized.answer());
    assert_eq!(hook.taken(), []);
}

#[test]
fn a_body_changed_after_signing_is_refused() {
    let hook = Hook::start();
    let changed = PULL_REQUEST.replace("67", "68");
    let request = format!(
        "POST /github HTTP/1.1\r\nX-GitHub-Event: pull_request\r\nX-GitHub-Delivery: {DELIVERY}\r\n\
         X-Hub-Signature-256: {}\r\nContent-Length: {}\r\n\r\n{changed}",
        Sent::github("pull_request", PULL_REQUEST).signature(),
        changed.len()
    );

    assert_eq!(hook.send(request.as_bytes()), Status::Unauthorized.answer());
    assert_eq!(hook.taken(), []);
}

#[test]
fn another_path_or_method_is_not_found_even_signed() {
    let hook = Hook::start();

    let elsewhere = hook.send(
        Sent {
            path: "/",
            ..Sent::github("pull_request", PULL_REQUEST)
        }
        .request()
        .as_bytes(),
    );
    let fetched = hook.send(b"GET /github HTTP/1.1\r\nHost: ai.example.ts.net\r\n\r\n");

    assert_eq!(elsewhere, Status::NotFound.answer());
    assert_eq!(fetched, Status::NotFound.answer());
    assert_eq!(hook.taken(), []);
}

#[test]
fn a_body_over_githubs_cap_is_refused_before_it_is_read() {
    let hook = Hook::start();
    let request = format!(
        "POST /github HTTP/1.1\r\nX-GitHub-Event: pull_request\r\nX-GitHub-Delivery: {DELIVERY}\r\n\
         X-Hub-Signature-256: {}\r\nContent-Length: {}\r\n\r\n",
        Sent::github("pull_request", "").signature(),
        BODY_MAX + 1
    );

    assert_eq!(hook.send(request.as_bytes()), Status::NotFound.answer());
}

/// Break: reserve each body's declared length before its bytes arrive, and two heads with no body hold the whole
/// budget, so the delivery is refused.
#[test]
fn heads_with_no_body_hold_no_room_from_a_delivery() {
    let hook = Hook::start();
    let head = format!(
        "POST /github HTTP/1.1\r\nX-GitHub-Event: pull_request\r\nX-GitHub-Delivery: {DELIVERY}\r\n\
         X-Hub-Signature-256: {}\r\nContent-Length: {}\r\n\r\n",
        Sent::github("pull_request", "").signature(),
        BODIES / 2
    );
    let held: Vec<TcpStream> = (0..2)
        .map(|_| {
            let mut sender = TcpStream::connect(hook.addr).unwrap();
            sender.write_all(head.as_bytes()).unwrap();
            sender
        })
        .collect();
    #[expect(
        clippy::disallowed_methods,
        reason = "nothing says that the listener read a head"
    )]
    thread::sleep(HEADS_READ);

    assert_eq!(
        hook.deliver("pull_request", PULL_REQUEST),
        Status::Accepted.answer()
    );

    assert_eq!(hook.taken().len(), 1);
    drop(held);
}

/// Break: tell the daemon of requests alone whose time ran out, and it never hears of a delivery refused for room.
#[test]
fn a_delivery_the_bodies_leave_no_room_for_answers_503_and_the_daemon_is_told() {
    let hook = Hook::start();
    let half = BODIES / 2;
    let head = format!(
        "POST /github HTTP/1.1\r\nX-GitHub-Event: pull_request\r\nX-GitHub-Delivery: {DELIVERY}\r\n\
         X-Hub-Signature-256: {}\r\nContent-Length: {half}\r\n\r\n",
        Sent::github("pull_request", "").signature(),
    );
    let held: Vec<TcpStream> = (0..2)
        .map(|_| {
            let mut sender = TcpStream::connect(hook.addr).unwrap();
            sender.write_all(head.as_bytes()).unwrap();
            sender.write_all(&vec![b' '; half - 1]).unwrap();
            sender
        })
        .collect();
    #[expect(
        clippy::disallowed_methods,
        reason = "nothing says that the listener read a body"
    )]
    thread::sleep(HEADS_READ);

    assert_eq!(
        hook.deliver("pull_request", PULL_REQUEST),
        Status::Unavailable.answer()
    );

    // The two bodies end before their time does, so the word is of the delivery.
    drop(held);
    hook.taken.missed.wait(1);
}

#[test]
fn a_header_given_twice_is_refused() {
    let hook = Hook::start();
    let request = format!(
        "POST /github HTTP/1.1\r\nX-GitHub-Event: pull_request\r\nX-GitHub-Delivery: {DELIVERY}\r\n\
         X-Hub-Signature-256: {sig}\r\nContent-Length: {len}\r\nContent-Length: {len}\r\n\r\n{PULL_REQUEST}",
        sig = Sent::github("pull_request", PULL_REQUEST).signature(),
        len = PULL_REQUEST.len()
    );

    assert_eq!(hook.send(request.as_bytes()), Status::NotFound.answer());
    assert_eq!(hook.taken(), []);
}

#[test]
fn a_redelivery_is_accepted_and_handed_on_once() {
    let hook = Hook::start();

    assert_eq!(
        hook.deliver("pull_request", PULL_REQUEST),
        Status::Accepted.answer()
    );
    assert_eq!(
        hook.deliver("pull_request", PULL_REQUEST),
        Status::Accepted.answer()
    );

    assert_eq!(hook.taken().len(), 1);
}

/// Break: record the delivery only after the hand-off; the second connection hands it on too.
#[test]
fn a_redelivery_while_the_first_is_being_handed_is_not_handed_again() {
    let hook = Hook::start();
    hook.taken.hold.close();
    let first = hook.clone();
    let handing = thread::spawn(move || first.deliver("pull_request", PULL_REQUEST));
    hook.taken.hold.entered();
    let second = hook.clone();
    let redelivered = thread::spawn(move || second.deliver("pull_request", PULL_REQUEST));
    #[expect(
        clippy::disallowed_methods,
        reason = "nothing says that the second delivery waits for the first"
    )]
    thread::sleep(WAITING);

    hook.taken.hold.open();

    assert_eq!(handing.join().unwrap(), Status::Accepted.answer());
    assert_eq!(redelivered.join().unwrap(), Status::Accepted.answer());
    assert_eq!(hook.taken().len(), 1);
}

/// Break: drop a redelivery while the first is being handed on; the first fails and the event is lost.
#[test]
fn a_redelivery_waiting_on_a_hand_off_that_fails_hands_it_on_itself() {
    let hook = Hook::start();
    hook.taken.hold.close();
    let first = hook.clone();
    let handing = thread::spawn(move || first.deliver("pull_request", PULL_REQUEST));
    hook.taken.hold.entered();
    let second = hook.clone();
    let redelivered = thread::spawn(move || second.deliver("pull_request", PULL_REQUEST));
    #[expect(
        clippy::disallowed_methods,
        reason = "nothing says that the second delivery waits for the first"
    )]
    thread::sleep(WAITING);

    hook.taken.refuse_next.store(true, Ordering::SeqCst);
    hook.taken.hold.open();

    assert_eq!(handing.join().unwrap(), Status::Unavailable.answer());
    assert_eq!(redelivered.join().unwrap(), Status::Accepted.answer());
    assert_eq!(hook.taken().len(), 1);
}

#[test]
fn a_signed_ping_is_accepted_and_handed_to_no_one() {
    let hook = Hook::start();

    assert_eq!(hook.deliver("ping", PING), Status::Accepted.answer());
    assert_eq!(hook.taken(), []);
}

#[test]
fn a_delivery_the_daemon_does_not_take_answers_503_and_its_redelivery_is_handed_on() {
    let hook = Hook::start();
    hook.taken.down.store(true, Ordering::SeqCst);

    assert_eq!(
        hook.deliver("pull_request", PULL_REQUEST),
        Status::Unavailable.answer()
    );
    hook.taken.missed.wait(1);
    hook.taken.down.store(false, Ordering::SeqCst);
    assert_eq!(
        hook.deliver("pull_request", PULL_REQUEST),
        Status::Accepted.answer()
    );

    assert_eq!(hook.taken().len(), 1);
}

#[test]
fn a_connection_past_the_limit_waits_for_a_slot_and_is_answered() {
    let hook = Hook::start();
    // The listener accepts in connect order, so these hold every slot first, each until its body is due.
    let request = Sent::github("pull_request", PULL_REQUEST).request();
    let mut held: Vec<TcpStream> = (0..CONNECTIONS)
        .map(|_| {
            let mut sender = TcpStream::connect(hook.addr).unwrap();
            sender
                .write_all(&request.as_bytes()[..request.len() - 10])
                .unwrap();
            sender
        })
        .collect();
    let mut waiting = TcpStream::connect(hook.addr).unwrap();
    waiting.write_all(request.as_bytes()).unwrap();
    waiting
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();

    let unanswered = waiting.read(&mut [0; 1]).unwrap_err();
    assert!(
        matches!(
            unanswered.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut
        ),
        "{unanswered}"
    );
    assert_eq!(hook.taken(), []);

    drop(held.pop());
    waiting.set_read_timeout(Some(UNANSWERED)).unwrap();
    let mut answer = String::new();
    waiting.read_to_string(&mut answer).unwrap();

    assert_eq!(answer, Status::Accepted.answer());
    assert_eq!(hook.taken().len(), 1);
    hook.taken.missed.wait(1);
    drop(held);
}

#[test]
fn a_head_sent_too_slowly_is_refused_at_the_head_deadline() {
    let deadlines = Deadlines {
        head: Duration::from_millis(200),
        read: Duration::from_secs(20),
    };
    let hook = Hook::within(deadlines);
    // The listener counts from its accept, which comes after this.
    let started = Instant::now();
    let mut stream = TcpStream::connect(hook.addr).unwrap();
    stream.set_read_timeout(Some(UNANSWERED)).unwrap();
    stream.write_all(b"POST /github HTTP/1.1\r\n").unwrap();

    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();

    assert_eq!(answer, Status::NotFound.answer());
    // Without a deadline of its own the head is refused with the body, at the read deadline.
    let elapsed = started.elapsed();
    assert!(
        (deadlines.head..deadlines.read).contains(&elapsed),
        "{elapsed:?}"
    );
    hook.taken.missed.wait(1);
}

#[test]
fn a_body_sent_too_slowly_is_refused_at_the_read_deadline_and_handed_to_no_one() {
    let deadlines = Deadlines {
        head: Duration::from_secs(20),
        read: Duration::from_millis(300),
    };
    let hook = Hook::within(deadlines);
    let request = Sent::github("pull_request", PULL_REQUEST).request();
    // The listener counts from its accept, which comes after this.
    let started = Instant::now();
    let mut stream = TcpStream::connect(hook.addr).unwrap();
    stream.set_read_timeout(Some(UNANSWERED)).unwrap();
    stream
        .write_all(&request.as_bytes()[..request.len() - 10])
        .unwrap();

    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();

    assert_eq!(answer, Status::NotFound.answer());
    let elapsed = started.elapsed();
    // Without a deadline of its own the body is refused at the head's.
    assert!(
        (deadlines.read..deadlines.head).contains(&elapsed),
        "{elapsed:?}"
    );
    assert_eq!(hook.taken(), []);
    hook.taken.missed.wait(1);
}

/// Break: take the author's type for none, and our App's comment is one from outside; read no `private`, and in a
/// private repository a member who shows the membership to nobody is one.
#[test]
fn a_comment_from_outside_a_public_repository_is_handed_on_by_its_number_and_its_writer_s_tie()
 {
    let hook = Hook::start();
    let comment = |private: bool, login: &str, kind: &str, association: &str| {
        format!(
            r#"{{"repository": {{"full_name": "ada/company", "private": {private}}}, "issue": {{"number": 67}},
                "comment": {{"id": 5, "user": {{"login": "{login}", "type": "{kind}", "id": 41}},
                "author_association": "{association}", "body": "words"}}}}"#
        )
    };
    let from = |by: By| {
        Some(OutsidePost {
            posted: PostId::Comment(5),
            by,
        })
    };
    let app = APP_LOGIN.trim_start_matches("app/");
    let cases = [
        (comment(false, "bo", "User", "MEMBER"), None),
        (comment(false, &format!("{app}[bot]"), "Bot", "NONE"), None),
        (comment(false, app, "User", "NONE"), from(By::Other)),
        (
            comment(false, "tool[bot]", "Bot", "CONTRIBUTOR"),
            from(By::Bot),
        ),
        (
            comment(false, "cy", "User", "CONTRIBUTOR"),
            from(By::Contributor(41)),
        ),
        (comment(false, "cy", "User", "NONE"), from(By::Other)),
        (comment(true, "cy", "User", "NONE"), None),
    ];
    for (turn, (body, outside)) in cases.iter().enumerate() {
        let delivery = format!("72d3162e-cc78-11e3-81ab-4c9367dc09{turn:02}");
        let sent = Sent {
            delivery: &delivery,
            ..Sent::github("issue_comment", body)
        };
        assert_eq!(
            hook.send(sent.request().as_bytes()),
            Status::Accepted.answer()
        );
        let taken = hook.taken();
        let event = taken.last().unwrap();
        assert_eq!(
            (event.number, event.outside),
            (Some(67), *outside),
            "{body}"
        );
    }
    assert_eq!(hook.taken().len(), cases.len());
}

#[test]
fn the_secret_is_read_from_a_600_file_of_64_hex_characters() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.secret(KEY.as_bytes(), 0o600);

    assert!(Secret::read(&path).is_ok());
}

#[test]
fn a_secret_others_may_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.secret(KEY.as_bytes(), 0o640);

    assert!(matches!(
        Secret::read(&path),
        Err(SecretError::Open { mode: 0o640, .. })
    ));
}

#[test]
fn a_secret_behind_a_link_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.secret(KEY.as_bytes(), 0o600);
    let link = dir.path().join("link");
    symlink(&target, &link).unwrap();

    assert!(matches!(Secret::read(&link), Err(SecretError::Link { .. })));
}

#[test]
fn a_secret_that_is_a_pipe_or_a_folder_is_refused_without_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let pipe = dir.path().join("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());

    assert!(matches!(
        Secret::read(&pipe),
        Err(SecretError::NotAFile { .. })
    ));
    assert!(matches!(
        Secret::read(dir.path()),
        Err(SecretError::NotAFile { .. })
    ));
}

#[test]
fn a_secret_of_anything_but_64_hex_characters_is_refused_and_named_without_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    for bytes in [
        format!("{KEY}\n"),
        KEY[..63].to_owned(),
        format!("{}g", &KEY[..63]),
        format!("{KEY}0"),
    ] {
        let path = dir.secret(bytes.as_bytes(), 0o600);

        let refused = Secret::read(&path).unwrap_err();

        assert!(matches!(refused, SecretError::NotHex { .. }), "{bytes:?}");
        assert!(!refused.to_string().contains(&KEY[..16]));
    }
}

#[test]
fn the_secret_prints_none_of_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let secret = Secret::read(&dir.secret(KEY.as_bytes(), 0o600)).unwrap();

    assert_eq!(format!("{secret:?}"), "Secret(..)");
}

/// The daemon's route behind the announcing one: it echoes each ask.
struct Echo;

impl Handler for Echo {
    fn routes(&self) -> &'static [&'static str] {
        &[GitHubRoute::NAME]
    }

    fn handle(&self, _: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        Reply::Answer(ask.to_owned())
    }
}

/// The board's PRs behind the announcing route: each event they hear.
#[derive(Default)]
struct Heard(Mutex<Vec<GitHubEvent>>);

impl Hears for Heard {
    fn hear(&self, event: &GitHubEvent) {
        self.0
            .lock()
            .expect("an unpoisoned list")
            .push(event.clone());
    }
}

#[test]
fn events_are_announced_as_one_until_heard_and_each_still_reaches_its_route() {
    let (arrived, heard) = mpsc::sync_channel(1);
    let caller = Caller {
        pid: 1,
        pid_version: 1,
    };
    let prs = Arc::new(Heard::default());
    let buttons = Arc::new(Heard::default());
    let route = Arrivals {
        route: Echo,
        hears: vec![prs.clone(), buttons.clone()],
        arrived,
    };
    let hand = |ask: Box<RawValue>| {
        let answer = route.handle(&caller, GitHubRoute::NAME, &ask);
        assert!(
            matches!(&answer, Reply::Answer(echoed) if echoed.get() == ask.get()),
            "{answer:?}"
        );
    };
    let say = |text: &str| hand(to_raw_value(text).expect("a text's JSON"));
    assert_eq!(route.routes(), [GitHubRoute::NAME]);
    say("first");
    say("second");
    assert_eq!(heard.try_iter().count(), 1);
    say("third");
    assert_eq!(heard.try_iter().count(), 1);
    drop(heard);
    say("fourth");
    assert_eq!(
        *prs.0.lock().expect("an unpoisoned list"),
        [],
        "a text is no event"
    );

    let event = GitHubEvent {
        delivery: Some(DELIVERY.parse().expect("a delivery id")),
        kind: Kind::PullRequest,
        repo: "ada/company".parse().expect("a repo"),
        number: Some(9),
        head: None,
        outside: None,
        going: false,
        change: None,
        branch: None,
        workflow: None,
        base: None,
        draft: None,
    };
    hand(to_raw_value(&event).expect("an event's JSON"));
    for one in [prs, buttons] {
        assert_eq!(
            *one.0.lock().expect("an unpoisoned list"),
            std::slice::from_ref(&event)
        );
    }
}

/// Break: end the listener at the first accept that fails for want of a descriptor, or tell the daemon of no delivery
/// lost by it.
#[test]
fn a_delivery_the_listener_has_no_descriptor_for_is_asked_for_again() {
    let test = "hook::a_delivery_the_listener_has_no_descriptor_for_is_asked_for_again";
    let Some(process) = Crowded::child(test) else {
        return;
    };
    let hook = Hook::start();

    let knock = process.knock(&At::Tcp(hook.addr));
    process.turned_away();
    drop(knock);

    hook.taken.missed.wait(1);
    assert_eq!(hook.deliver("ping", PING), Status::Accepted.answer());
}
