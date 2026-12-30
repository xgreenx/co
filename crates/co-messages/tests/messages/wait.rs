//! `msg.wait`: a poll answers the caller's unread messages once one is due by Python's `settled`, or none when its
//! time is up, and the wait's first poll answers at once what is unread when it starts; it wakes on the caller's own
//! mail, whatever delivered it, and never holds the mailroom while it looks.

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicU32,
            Ordering,
        },
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    CompanySession,
    Refusal,
    SystemClock,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_fixtures::member_name;
use co_messages::{
    answer::{
        Answer,
        Asking,
        Identify,
        Served,
    },
    envelope::{
        Arrived,
        Received,
        WaitAsk,
        WaitRoute,
    },
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            MessageId,
            Record,
            Sent,
        },
        room::Room,
    },
    msg::{
        delivered::{
            Delivered,
            Deliveries,
        },
        shown::Shown,
        wait::{
            GRACE,
            Heard,
            Hearing,
            LOOK,
            Wait,
        },
    },
};
use co_store::roster::Directory;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde_json::value::to_raw_value;
use tempfile::TempDir;

const DEV: &str = "local_dev";
/// A Claude Code session that joined as the developer: it waits on the developer's inbox, and the mod's deliveries are
/// its own.
const JOINED: &str = "local_joined";
const LEAD: &str = "local_lead";

/// The developer's quiet window in these tests.
const QUIET: Duration = Duration::from_secs(300);

/// Long enough that only a wait that never answers reaches it.
const BOUND: Duration = Duration::from_secs(20);
/// A look for a test that waits one out.
const SOON: Duration = Duration::from_millis(300);

/// A message to the developer, `ago` before now, from `from`.
struct Message {
    id: u32,
    ago: Duration,
    from: &'static str,
    to: &'static str,
    notice: bool,
}

impl Message {
    /// A message from the lead to the developer, long past its quiet window.
    fn due(id: u32) -> Message {
        Message {
            id,
            ago: Duration::from_secs(3600),
            from: LEAD,
            to: DEV,
            notice: false,
        }
    }

    /// One logged `ago` before now.
    fn ago(self, ago: Duration) -> Message {
        Message { ago, ..self }
    }

    fn notice(self) -> Message {
        Message {
            notice: true,
            ..self
        }
    }

    fn from(self, from: &'static str) -> Message {
        Message { from, ..self }
    }

    fn to(self, to: &'static str) -> Message {
        Message { to, ..self }
    }

    /// Its id, counted from the daemon's first: the only range its mailroom appends.
    fn id(&self) -> MessageId {
        let first: u32 = MessageId::DAEMON
            .to_string()
            .trim_start_matches("M-")
            .parse()
            .unwrap_or_else(|e| panic!("{e}"));
        format!("M-{}", first + self.id)
            .parse()
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// What a poll answers for `messages`, sent by `senders`.
    fn arrived(messages: &[&Message], senders: &[&str]) -> Option<Arrived> {
        Some(Arrived {
            ids: messages.iter().map(|message| message.id()).collect(),
            senders: senders.iter().map(|name| member_name(name)).collect(),
            unread: u32::try_from(messages.len()).unwrap_or_else(|e| panic!("{e}")),
        })
    }

    fn record(&self) -> Record {
        Record::Sent(self.sent())
    }

    fn sent(&self) -> Sent {
        let at = Timestamp::now()
            - SignedDuration::try_from(self.ago).unwrap_or_else(|e| panic!("{e}"));
        Sent {
            id: self.id(),
            at: At::exact(at),
            sender: self.from.into(),
            name: self.from.trim_start_matches("local_").into(),
            to: vec![self.to.into()],
            address: self.to.into(),
            text: format!("message {}", self.id),
            meeting: None,
            notice: self.notice,
            no_deadline: false,
            answer: false,
            reply: None,
            asks_back: false,
            acts: Vec::new(),
            files: Vec::new(),
            moved_from: None,
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
            teller: None,
        }
    }
}

/// The developer's hearing: a quiet window, a scripted stop, and while `managers` is set only their messages heard. A
/// wait asks the member's facts by the member, or the fake panics. Counts its looks and says each on `looking`; the
/// first runs until `held` lets it go.
#[derive(Default)]
struct Ear {
    kept: Mutex<VecDeque<bool>>,
    managers: Option<Vec<String>>,
    looks: AtomicU32,
    looking: Option<Sender<()>>,
    held: Mutex<Option<Receiver<()>>>,
}

impl Hearing for Ear {
    fn look(&self) -> Box<dyn Heard + '_> {
        self.looks.fetch_add(1, Ordering::SeqCst);
        if let Some(looking) = &self.looking {
            let _ = looking.send(());
        }
        if let Some(held) = self.held.lock().unwrap_or_else(|e| panic!("{e}")).take() {
            let _ = held.recv_timeout(BOUND);
        }
        Box::new(self)
    }
}

impl Heard for &Ear {
    fn heard(&self, _: &CompanySession, sent: &Sent) -> bool {
        self.managers
            .as_ref()
            .is_none_or(|managers| managers.contains(&sent.sender))
    }

    fn quiet(&self, member: &CompanySession) -> Duration {
        assert_eq!(member.as_str(), DEV, "the quiet window is the member's");
        QUIET
    }

    fn rushes(&self, _: &Sent) -> bool {
        false
    }

    fn stopped(&self, _: &CompanySession) -> bool {
        panic!("a wait asks whether the member is kept, not which keeps it")
    }

    fn in_wake(&self, _: &CompanySession) -> bool {
        panic!("a wait asks whether the member is kept, not which keeps it")
    }

    fn asleep(&self, _: &CompanySession) -> bool {
        panic!("a wait asks whether the member is kept, not which keeps it")
    }

    fn kept(&self, member: &CompanySession) -> bool {
        assert_eq!(member.as_str(), DEV, "a stop or a wake is the member's");
        self.kept
            .lock()
            .unwrap_or_else(|e| panic!("{e}"))
            .pop_front()
            .unwrap_or(false)
    }
}

/// The developer asking its wait.
#[derive(Clone)]
struct Poller(Arc<Wait>);

impl Poller {
    /// The developer's poll `ask`, and how long it took.
    fn poll(&self, ask: WaitAsk) -> (Option<Arrived>, Duration) {
        let started = Instant::now();
        let arrived = self
            .0
            .answer(&joined(), ask)
            .unwrap_or_else(|e| panic!("{e}"));
        (arrived, started.elapsed())
    }

    /// The developer's poll `ask`, run on its own thread.
    fn aside(&self, ask: WaitAsk) -> Receiver<(Option<Arrived>, Duration)> {
        let (answered, answer) = mpsc::channel();
        let poller = self.clone();
        thread::spawn(move || {
            let _ = answered.send(poller.poll(ask));
        });
        answer
    }
}

/// The joined session, asking as the developer.
fn joined() -> Asking {
    Asking {
        name: member_name("dev"),
        member: DEV.parse().unwrap_or_else(|e| panic!("{e}")),
        session: JOINED.parse().unwrap_or_else(|e| panic!("{e}")),
    }
}

/// A mailroom holding `messages`, the developer's wait over it, the daemon's delivered record, and the folder that
/// holds both.
struct Desk {
    _folder: TempDir,
    room: Arc<Room>,
    ear: Arc<Ear>,
    deliveries: Arc<Deliveries>,
    poller: Poller,
}

impl Desk {
    fn new(ear: Ear, messages: &[Message]) -> Desk {
        Desk::looking(ear, messages, LOOK)
    }

    /// A desk whose wait looks again `every` so often.
    fn looking(ear: Ear, messages: &[Message], every: Duration) -> Desk {
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let mailroom = Mailroom::start(
            &folder.path().join("messages"),
            &history,
            At::exact(Timestamp::now()),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let records: Vec<Record> = messages.iter().map(Message::record).collect();
        let room = Arc::new(Room::of(mailroom));
        room.add(records).unwrap_or_else(|e| panic!("{e}"));
        let ear = Arc::new(ear);
        let deliveries = Arc::new(Deliveries::open(
            folder.path().join(Deliveries::FILE),
            folder.path().join("projects"),
        ));
        let wait = Arc::new(Wait::new(
            Arc::clone(&room),
            ear.clone(),
            Arc::clone(&deliveries),
            Arc::new(SystemClock),
            every,
        ));
        Desk {
            _folder: folder,
            room,
            ear,
            deliveries,
            poller: Poller(wait),
        }
    }

    /// Records `messages` as delivered to the joined session now.
    fn delivered(&self, messages: &[&Message]) {
        let shown = Shown {
            whole: messages
                .iter()
                .map(|message| {
                    Received::of(&message.sent(), &Directory::default())
                        .unwrap_or_else(|e| panic!("{e}"))
                })
                .collect(),
            named: Vec::new(),
        };
        let unread = shown.ids().collect();
        let delivered = Delivered {
            to: &joined(),
            conversation: None,
            shown: &shown,
            at: At::exact(Timestamp::now()),
        };
        self.deliveries
            .record(delivered, &unread, &Directory::default())
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// A poll of `poll` after the wait's first.
    fn poll(&self, poll: Duration) -> (Option<Arrived>, Duration) {
        self.poller.poll(WaitAsk { poll, first: false })
    }

    /// The wait's first poll, of `poll`.
    fn start(&self, poll: Duration) -> (Option<Arrived>, Duration) {
        self.poller.poll(WaitAsk { poll, first: true })
    }

    fn poll_aside(&self, poll: Duration) -> Receiver<(Option<Arrived>, Duration)> {
        self.poller.aside(WaitAsk { poll, first: false })
    }

    fn append(&self, message: &Message) {
        self.room
            .add(vec![message.record()])
            .unwrap_or_else(|e| panic!("{e}"));
    }

    fn looks(&self) -> u32 {
        self.ear.looks.load(Ordering::SeqCst)
    }
}

/// One look at two messages reads the company once. Break: ask the hearing for a look at each
/// message, and the look takes three.
#[test]
fn a_due_message_answers_at_once() {
    let first = Message::due(1);
    let second = Message::due(2).from("local_dev-2");
    let desk = Desk::new(
        Ear::default(),
        &[Message::due(1), Message::due(2).from("local_dev-2")],
    );
    let (answer, took) = desk.poll(BOUND);
    assert_eq!(
        answer,
        Message::arrived(&[&first, &second], &["lead", "dev-2"])
    );
    assert!(took < LOOK, "{took:?}");
    assert_eq!(desk.looks(), 1);
}

/// A Claude session that joined as the developer waits on the developer's inbox, keyed by its roster id, not on an
/// inbox of its own session's id.
#[test]
fn a_joined_session_waits_on_its_member_s_inbox() {
    let first = Message::due(1);
    let desk = Desk::new(Ear::default(), &[Message::due(1)]);
    let joined = Asking {
        name: member_name("dev"),
        member: DEV.parse().unwrap_or_else(|e| panic!("{e}")),
        session: "local_joined".parse().unwrap_or_else(|e| panic!("{e}")),
    };
    let ask = WaitAsk {
        poll: BOUND,
        first: false,
    };
    let answer = desk
        .poller
        .0
        .answer(&joined, ask)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(answer, Message::arrived(&[&first], &["lead"]));
}

#[test]
fn a_message_inside_its_quiet_window_and_grace_answers_once_the_clock_passes_them() {
    let ripe_in = Duration::from_millis(1500);
    // The message is logged after this moment, so it is due no sooner than `ripe`, however long the desk takes to set.
    let ripe = Timestamp::now() + SignedDuration::try_from(ripe_in).unwrap_or_default();
    let early = Message::due(1).ago(QUIET + GRACE - ripe_in);
    let desk = Desk::new(
        Ear::default(),
        &[Message::due(1).ago(QUIET + GRACE - ripe_in)],
    );
    let (answer, took) = desk.poll(BOUND);
    let answered = Timestamp::now();
    assert_eq!(answer, Message::arrived(&[&early], &["lead"]));
    assert!(
        answered >= ripe,
        "answered at {answered}, before it was due at {ripe}"
    );
    assert!(
        took < LOOK,
        "waited for a look, not the moment it was due: {took:?}"
    );
}

/// A message unread when the wait starts answers its first poll inside its quiet window and grace, but not
/// before the hook of the call that started the wait could deliver it. Break: judge the first poll like any other, and
/// a wait started just after an answer landed sleeps out the window; answer it at once, and each such message wakes
/// the session a second time.
#[test]
fn a_message_unread_when_the_wait_starts_answers_after_one_look() {
    let message = Message::due(1).ago(Duration::from_secs(1));
    let desk = Desk::looking(
        Ear::default(),
        &[Message::due(1).ago(Duration::from_secs(1))],
        SOON,
    );
    let (answer, took) = desk.start(BOUND);
    assert_eq!(answer, Message::arrived(&[&message], &["lead"]));
    assert!(took >= SOON && took < BOUND, "{took:?}");
}

/// A later poll leaves a message inside its quiet window and grace, so the mod hands it to a session that is up first.
/// Break: answer every poll as the first, and each poll of a waiting member skips the window.
#[test]
fn a_later_poll_leaves_a_message_to_its_quiet_window() {
    let desk = Desk::new(
        Ear::default(),
        &[Message::due(1).ago(Duration::from_secs(1))],
    );
    assert_eq!(desk.poll(Duration::ZERO).0, None);
}

/// A message that lands during the wait and that the hook posts to the session, as on a turn's last tool
/// result, still ends the wait once due while unread. Break: leave a delivered message to the turn that took it, and
/// the wait sleeps out its poll.
#[test]
fn a_message_the_hook_delivers_during_the_wait_answers_once_due() {
    let ripe_in = Duration::from_millis(1500);
    let desk = Desk::new(Ear::default(), &[]);
    let answer = desk.poll_aside(BOUND);
    // The message is logged after this moment, so it is due no sooner than `ripe`, however late the wait started.
    let ripe = Timestamp::now() + SignedDuration::try_from(ripe_in).unwrap_or_default();
    let landed = Message::due(1).ago(QUIET + GRACE - ripe_in);
    desk.append(&Message::due(1).ago(QUIET + GRACE - ripe_in));
    desk.delivered(&[&landed]);
    let (answer, took) = answer.recv().unwrap_or_else(|e| panic!("{e}"));
    let answered = Timestamp::now();
    assert_eq!(answer, Message::arrived(&[&landed], &["lead"]));
    assert!(
        answered >= ripe,
        "answered at {answered}, before it was due at {ripe}"
    );
    assert!(took < BOUND, "{took:?}");
}

#[test]
fn a_stopped_member_answers_none_at_the_poll_s_end() {
    let ear = Ear {
        kept: Mutex::new(VecDeque::from(vec![true; 4])),
        ..Ear::default()
    };
    let desk = Desk::new(ear, &[Message::due(1)]);
    let poll = Duration::from_millis(300);
    let (answer, took) = desk.poll(poll);
    assert_eq!(answer, None);
    assert!(took >= poll, "{took:?}");
    assert!(took < LOOK, "{took:?}");
}

/// Break: drop the look at each [`LOOK`] and a stop lifted waits for the next message.
#[test]
fn a_stop_lifted_answers_within_a_look() {
    let message = Message::due(1);
    let ear = Ear {
        kept: Mutex::new(VecDeque::from([true])),
        ..Ear::default()
    };
    let desk = Desk::looking(ear, &[Message::due(1)], SOON);
    let (answer, took) = desk.poll(BOUND);
    assert_eq!(answer, Message::arrived(&[&message], &["lead"]));
    assert!(took >= SOON - Duration::from_millis(100), "{took:?}");
    assert!(took < BOUND, "{took:?}");
}

/// Break: look at the company though no message that prompts is unread, and each idle member's wait reads its stop and
/// its wake every [`LOOK`].
#[test]
fn a_notice_alone_never_answers_and_rides_with_a_message_that_does() {
    let notice = Message::due(1).notice();
    let desk = Desk::new(Ear::default(), &[Message::due(1).notice()]);
    let (answer, _) = desk.poll(Duration::from_millis(300));
    assert_eq!(answer, None);
    assert_eq!(desk.looks(), 0);
    let message = Message::due(2).from("local_dev-2");
    let answer = desk.poll_aside(BOUND);
    desk.append(&Message::due(2).from("local_dev-2"));
    let (answer, took) = answer.recv_timeout(BOUND).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        answer,
        Message::arrived(&[&notice, &message], &["lead", "dev-2"])
    );
    assert!(took < LOOK, "slept past the message: {took:?}");
}

#[test]
fn under_the_owners_hold_only_the_managers_messages_are_heard() {
    let ear = Ear {
        managers: Some(vec!["local_manager".into()]),
        ..Ear::default()
    };
    let desk = Desk::new(ear, &[Message::due(1)]);
    let (answer, _) = desk.poll(Duration::from_millis(300));
    assert_eq!(answer, None);
    let held = Message::due(2).from("local_manager");
    desk.append(&Message::due(2).from("local_manager"));
    let (answer, _) = desk.poll(Duration::from_millis(300));
    assert_eq!(answer, Message::arrived(&[&held], &["manager"]));
}

#[test]
fn a_zero_poll_looks_once() {
    let desk = Desk::new(Ear::default(), &[]);
    let (answer, took) = desk.poll(Duration::ZERO);
    assert_eq!(answer, None);
    assert!(took < LOOK, "{took:?}");
    let message = Message::due(1);
    desk.append(&Message::due(1));
    let (answer, _) = desk.poll(Duration::ZERO);
    assert_eq!(answer, Message::arrived(&[&message], &["lead"]));
}

/// The lead's unread message, which the owner's hold keeps back, has the wait look. Break: answer on any change of the
/// mailroom and another member's message ends the developer's wait.
#[test]
fn the_caller_s_own_message_wakes_the_wait_and_another_s_does_not() {
    let (looking, looks) = mpsc::channel();
    let ear = Ear {
        looking: Some(looking),
        managers: Some(vec!["local_manager".into()]),
        ..Ear::default()
    };
    let desk = Desk::new(ear, &[Message::due(1)]);
    let poll = Duration::from_millis(1500);
    let answer = desk.poll_aside(poll);
    looks
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("no look: {e}"));
    desk.append(&Message::due(2).to(LEAD));
    let (answer, took) = answer.recv_timeout(BOUND).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(answer, None);
    assert!(took >= poll, "{took:?}");
    assert_eq!(
        looks.try_iter().count(),
        1,
        "a look at the start and one at the poll's end"
    );

    let answer = desk.poll_aside(BOUND);
    looks
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("no look: {e}"));
    let started = Instant::now();
    let message = Message::due(3).from("local_manager");
    desk.append(&Message::due(3).from("local_manager"));
    let (answer, _) = answer.recv_timeout(BOUND).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(answer, Message::arrived(&[&message], &["manager"]));
    let took = started.elapsed();
    assert!(took < LOOK, "waited for a look, not the message: {took:?}");
}

/// Break: look with the mailroom held and the append waits out the look.
#[test]
fn an_append_lands_while_a_wait_looks() {
    let (looking, looks) = mpsc::channel();
    let (go, held) = mpsc::channel();
    let ear = Ear {
        looking: Some(looking),
        held: Mutex::new(Some(held)),
        ..Ear::default()
    };
    let desk = Desk::new(ear, &[Message::due(1)]);
    let _answer = desk.poll_aside(Duration::from_millis(300));
    looks
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("no look: {e}"));
    let appending = Instant::now();
    desk.append(&Message::due(2).to(LEAD));
    assert!(appending.elapsed() < BOUND / 2, "{:?}", appending.elapsed());
    drop(go);
}

/// Names any caller the developer.
struct Developer;

impl Identify for Developer {
    fn asking(&self, _caller: &Caller) -> Result<Asking, Refusal> {
        Ok(joined())
    }
}

#[test]
fn served_the_wait_answers_its_route_on_the_wire() {
    let message = Message::due(1);
    let desk = Desk::new(Ear::default(), &[Message::due(1)]);
    let wait = Wait::new(
        Arc::clone(&desk.room),
        desk.ear.clone(),
        Arc::clone(&desk.deliveries),
        Arc::new(SystemClock),
        LOOK,
    );
    let served: Served<WaitRoute, Wait> = Served::of(wait, Arc::new(Developer));
    let caller = Caller {
        pid: 4242,
        pid_version: 7,
    };
    let ask = WaitAsk {
        poll: Duration::from_secs(1),
        first: false,
    };
    let ask = to_raw_value(&ask).unwrap_or_else(|e| panic!("{e}"));
    let reply = served.handle(&caller, WaitRoute::NAME, &ask);
    let line = serde_json::to_string(&reply).unwrap_or_else(|e| panic!("{e}"));
    let reply: Reply<Option<Arrived>> =
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"));
    assert_eq!(
        reply,
        Reply::Answer(Message::arrived(&[&message], &["lead"]))
    );
}

#[test]
fn a_wait_that_found_nothing_by_its_bound_answers_none() {
    let reply: Reply<<WaitRoute as Route>::Answer> =
        serde_json::from_str(r#"{"answer": null}"#).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reply, Reply::Answer(None));
}
