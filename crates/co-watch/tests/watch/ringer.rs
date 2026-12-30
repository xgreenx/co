use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        VecDeque,
    },
    fmt::Debug,
    fs,
    io::{
        self,
        Write,
    },
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{
        Child,
        Command,
    },
    sync::{
        Arc,
        Condvar,
        LazyLock,
        Mutex,
        MutexGuard,
        atomic::{
            AtomicBool,
            AtomicUsize,
            Ordering,
        },
        mpsc,
    },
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
    At,
    Clock,
    CompanySession,
    Home,
    SessionRecord,
    SessionRecords,
    Sessions,
    SessionsError,
    daemon::{
        Daemon,
        Reply,
        Route,
        Unanswered,
    },
};
use co_fixtures::{
    logs::Warnings,
    member_name,
    staff::held,
};
use co_messages::{
    envelope::{
        Due,
        DueAsk,
        DueSet,
        HandedOver,
        HandoverAsk,
        HandoverRoute,
        LimitedAsk,
        LimitedRoute,
        MessageId,
        Overdue,
        Prompting,
        SentTo,
        Seq,
        SizedAsk,
        SizedRoute,
        UncalledAsk,
        UncalledRoute,
        UnheardAsk,
        UnheardRoute,
        UnwokenAsk,
        UnwokenRoute,
        WaitRoute,
    },
    messages::Ring,
};
use co_session::{
    session::SessionId,
    summon::WAKE_LIMIT,
};
use co_watch::{
    hook::{
        Reach,
        Wakeable,
    },
    ring::{
        Cuts,
        HELD,
        HOLD_GRACE,
        LIVE,
        Ports,
        Processes,
        RETRY,
        Ran,
        RingState,
        Ringer,
        Staff,
        Staffed,
        Tick,
        UNLISTED,
        UNREAD,
        WAKES_AT_ONCE,
        Wake,
        WakeEnd,
        Waker,
        Waking,
    },
    ringing::Ringing,
    state::StateFile,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use tracing::Level;

use crate::ring::{
    conversation,
    member,
};

mod calls;
mod idle;
mod notices;

const PEER: &str = "local_peer";
const CONVERSATION: &str = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2";
const NEWER: &str = "0d6b2f1e-9c4a-4e1b-8f3a-2b7c9d1e5a60";

/// The state of a ringer in which each of `members` last ran in [`CONVERSATION`].
fn resumed(members: &[&str]) -> RingState {
    let last = |id: &&str| (member(id), conversation(CONVERSATION));
    RingState {
        resumed: members.iter().map(last).collect(),
        ..RingState::default()
    }
}

fn id(id: &str) -> MessageId {
    id.parse().unwrap()
}

/// `msg.due` as the daemon answers it, or no answer while it is `down`.
#[derive(Default)]
struct Mailroom(Mutex<DueSet>, Mutex<bool>);

impl Mailroom {
    /// `name`'s unread prompting messages are `ids`, each `(id, summons)`, kept under the session `local_<name>`.
    fn owes(&self, name: &str, ids: &[(&str, bool)]) {
        self.owes_as(name, &format!("local_{name}"), ids);
    }

    /// The unread prompting messages kept under `session` are `ids`, each `(id, summons)`, the daemon labelling that
    /// session `name`. With no `ids` it is not listed, as the daemon lists no member with nothing due.
    fn owes_as(&self, name: &str, session: &str, ids: &[(&str, bool)]) {
        let due = &mut self.0.lock().unwrap().due;
        due.retain(|d| d.session.as_str() != session);
        if ids.is_empty() {
            return;
        }
        due.push(Due {
            name: member_name(name),
            session: member(session),
            ids: ids
                .iter()
                .map(|(i, summons)| Prompting {
                    id: id(i),
                    summons: *summons,
                })
                .collect(),
        });
    }

    /// The notices `ids` lie unread with `name` for too long, beside what it owes; none any more with no `ids`.
    fn lies(&self, name: &str, ids: &[&str]) {
        let overdue = &mut self.0.lock().unwrap().overdue;
        overdue.retain(|late| late.name.as_str() != name);
        if !ids.is_empty() {
            overdue.push(Overdue {
                name: member_name(name),
                session: member(&format!("local_{name}")),
                ids: ids.iter().map(|i| id(i)).collect(),
            });
        }
    }
}

impl Mailroom {
    /// The due set the daemon's last answer gave, none while it is down.
    fn due(&self) -> Option<DueSet> {
        (!*self.1.lock().unwrap()).then(|| self.0.lock().unwrap().clone())
    }
}

/// The staff: each name's session, the members in another harness, the owner's hold, and whether the roster
/// did not read. A tick reads the hold once, so `ticks` counts the ticks; `meanwhile` is what happens during the next one;
/// `reads` counts the reads. `done` counts the ticks once their `meanwhile` is over: the loop follows its files before
/// a tick.
#[derive(Default)]
struct Roster {
    sessions: BTreeMap<String, String>,
    launchers: BTreeSet<String>,
    off: BTreeSet<String>,
    /// The sessions that take no work: put to rest, or of no standing member.
    resting: BTreeSet<String>,
    /// By session, the conversation it began empty, which it left every other one for.
    cleared: BTreeMap<String, String>,
    /// By session, the folder that its chat runs in, where the daemon laid a conversation there.
    folders: BTreeMap<String, PathBuf>,
    /// The sessions whose chats the daemon exchanges right now.
    exchanging: Mutex<BTreeSet<String>>,
    hold: Mutex<bool>,
    unread: Mutex<bool>,
    ticks: AtomicUsize,
    meanwhile: Mutex<Option<Meanwhile>>,
    reads: AtomicUsize,
    done: Mutex<usize>,
    ticked: Condvar,
}

impl Staff for Roster {
    /// Each read answers from the fields as they stand at each question.
    fn read(&self) -> Box<dyn Staffed + '_> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Box::new(self)
    }
}

impl Staffed for &Roster {
    fn is_member(&self, session: &CompanySession) -> bool {
        self.sessions.values().any(|one| one == session.as_str())
    }

    fn is_claude(&self, session: &CompanySession) -> bool {
        !self.launchers.contains(session.as_str())
    }

    fn off(&self, session: &CompanySession) -> bool {
        self.off.contains(session.as_str())
    }

    fn current(
        &self,
        session: &CompanySession,
        last: Option<&SessionId>,
    ) -> Option<SessionId> {
        let cleared = self.cleared.get(session.as_str());
        cleared.map_or(last.cloned(), |cleared| Some(conversation(cleared)))
    }

    fn folder(&self, session: &CompanySession) -> Option<PathBuf> {
        self.folders.get(session.as_str()).cloned()
    }

    fn takes_work(&self, session: &CompanySession) -> bool {
        self.is_member(session) && !self.resting.contains(session.as_str())
    }

    fn is_exchanging(&self, session: &CompanySession) -> bool {
        self.exchanging.lock().unwrap().contains(session.as_str())
    }

    fn held(&self) -> Option<bool> {
        self.ticks.fetch_add(1, Ordering::SeqCst);
        let meanwhile = self.meanwhile.lock().unwrap().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        *self.done.lock().unwrap() += 1;
        self.ticked.notify_all();
        (!*self.unread.lock().unwrap()).then(|| *self.hold.lock().unwrap())
    }
}

/// The machine: the session records, the live pids with their start, the folders, the cut, what was ended, and how
/// many times the cuts were read.
#[derive(Default)]
struct Machine {
    records: Mutex<Vec<SessionRecord>>,
    /// Whether the session records do not read.
    unlisted: Mutex<bool>,
    running: Mutex<BTreeMap<u32, String>>,
    cut: BTreeSet<String>,
    ended: Mutex<Vec<(u32, bool)>>,
    ends: Condvar,
    cuts_read: AtomicUsize,
    /// The conversations whose last turn ended on the plan's usage limit.
    limited: Mutex<BTreeSet<String>>,
    /// The conversations whose transcript is gone.
    removed: BTreeSet<String>,
}

impl Machine {
    /// A live process `pid` runs `conversation`, recorded under `host` when the app started it.
    fn runs(&self, pid: u32, host: Option<&str>, conversation: &str) {
        self.running
            .lock()
            .unwrap()
            .insert(pid, format!("start {pid}"));
        self.records.lock().unwrap().push(SessionRecord {
            pid: Some(pid as i32),
            proc_start: Some(format!("start {pid}")),
            session_id: Some(conversation.to_owned()),
            host_session_id: host.map(str::to_owned),
            updated_at: Some(i64::from(pid)),
            ..SessionRecord::default()
        });
    }

    /// A record of `host` whose process is gone.
    fn left(&self, host: &str, conversation: &str) {
        self.records.lock().unwrap().push(SessionRecord {
            pid: Some(1),
            proc_start: Some("gone".into()),
            session_id: Some(conversation.to_owned()),
            host_session_id: Some(host.to_owned()),
            updated_at: Some(9),
            ..SessionRecord::default()
        });
    }
}

impl Processes for Machine {
    fn records(&self) -> Result<Sessions, SessionsError> {
        if *self.unlisted.lock().unwrap() {
            // No folder, so it does not list.
            return SessionRecords("/dev/null".into()).all();
        }
        Ok(Sessions(self.records.lock().unwrap().clone()))
    }

    fn alive(&self, record: &SessionRecord) -> bool {
        let running = self.running.lock().unwrap();
        record
            .pid
            .is_some_and(|pid| running.get(&(pid as u32)) == record.proc_start.as_ref())
    }

    fn started(&self, pid: u32) -> Option<String> {
        self.running.lock().unwrap().get(&pid).cloned()
    }

    fn end(&self, pid: u32, hard: bool) -> io::Result<()> {
        self.ended.lock().unwrap().push((pid, hard));
        self.ends.notify_all();
        Ok(())
    }

    fn folder(&self, conversation: &SessionId) -> Option<PathBuf> {
        let conversation = conversation.to_string();
        (!self.removed.contains(&conversation))
            .then(|| PathBuf::from(format!("/work/{conversation}")))
    }

    fn limited(&self, conversation: &SessionId) -> bool {
        self.limited
            .lock()
            .unwrap()
            .contains(&conversation.to_string())
    }

    fn cuts(&self) -> Box<dyn Cuts + '_> {
        self.cuts_read.fetch_add(1, Ordering::SeqCst);
        Box::new(self)
    }
}

impl Cuts for &Machine {
    fn cut(&self, session: &CompanySession) -> bool {
        self.cut.contains(session.as_str())
    }
}

/// What happens on the machine while a wake's claude or a tick runs.
type Meanwhile = Box<dyn FnOnce() + Send>;

/// The launch: each wake it ran, and how each ends, a clean end once the queue is empty. With a `pid` it reports
/// that claude started, then reads the file at `peek`, as another process would while the claude runs, and does
/// `meanwhile`. `ended` is how an earlier ringer's wake ended, by its transcript, a clean end in `continued` unless
/// set; `asked` the members it was asked of. `sizes` are the contexts each wake's last call read, in turn.
#[derive(Default)]
struct Launch {
    ran: Mutex<Vec<Wake>>,
    runs: Condvar,
    ends: Mutex<VecDeque<Result<Option<SessionId>, WakeEnd>>>,
    pid: Mutex<Option<u32>>,
    peek: Mutex<Option<PathBuf>>,
    seen: Mutex<Option<RingState>>,
    before: Mutex<Option<Meanwhile>>,
    meanwhile: Mutex<Option<Meanwhile>>,
    ended: Mutex<Option<WakeEnd>>,
    continued: Mutex<Option<SessionId>>,
    asked: Mutex<Vec<CompanySession>>,
    sizes: Mutex<VecDeque<Option<u64>>>,
}

impl Waker for Launch {
    fn launch(
        &self,
        wake: &Wake,
        launched: &mut dyn FnMut(u32) -> io::Result<()>,
    ) -> Result<Option<SessionId>, WakeEnd> {
        self.ran.lock().unwrap().push(wake.clone());
        self.runs.notify_all();
        if let Some(before) = self.before.lock().unwrap().take() {
            before();
        }
        if let Some(pid) = *self.pid.lock().unwrap() {
            launched(pid).unwrap();
        }
        if let Some(peek) = self.peek.lock().unwrap().as_ref() {
            let file: StateFile<RingState> = StateFile::open(peek.clone()).unwrap();
            *self.seen.lock().unwrap() = Some(file.state().clone());
        }
        if let Some(meanwhile) = self.meanwhile.lock().unwrap().take() {
            meanwhile();
        }
        self.ends
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(Some(wake.claude.clone())))
    }

    fn ended(&self, member: &CompanySession) -> Result<Option<SessionId>, WakeEnd> {
        self.asked.lock().unwrap().push(member.clone());
        let continued = self.continued.lock().unwrap().clone();
        self.ended
            .lock()
            .unwrap()
            .clone()
            .map_or(Ok(continued), Err)
    }

    fn context(&self, _member: &CompanySession) -> Option<u64> {
        self.sizes.lock().unwrap().pop_front().flatten()
    }

    fn compacted_at(&self, _member: &CompanySession) -> Option<u64> {
        Some(COMPACTED_AT)
    }
}

/// The context every member's conversation is compacted at.
pub(crate) const COMPACTED_AT: u64 = 350_000;

/// The doorbell: each session rung, each call as the chat it goes through and the chat called, and the sessions
/// nothing listens on.
#[derive(Default)]
struct Doorbell {
    rung: Mutex<Vec<String>>,
    passed: Mutex<Vec<(String, String)>>,
    deaf: BTreeSet<String>,
}

impl Ring for Doorbell {
    fn ring(&self, session: &CompanySession) -> bool {
        self.rung.lock().unwrap().push(session.as_str().to_owned());
        !self.deaf.contains(session.as_str())
    }

    fn pass(&self, by: &CompanySession, chat: &CompanySession) -> bool {
        let call = (by.as_str().to_owned(), chat.as_str().to_owned());
        self.passed.lock().unwrap().push(call);
        !self.deaf.contains(by.as_str())
    }
}

/// A clock the test moves, in seconds past [`Bench::now`].
#[derive(Default)]
struct Hands(Mutex<i64>);

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        Timestamp::from(Bench::now()) + SignedDuration::from_secs(*self.0.lock().unwrap())
    }
}

/// The daemon as the ringer's notices reach it: each one asked, answered unless it `refuses`. At a
/// hand-over it reads the file at `peek`, as another process would while the daemon posts it.
#[derive(Default)]
struct Notices {
    handovers: Mutex<Vec<HandoverAsk>>,
    sized: Mutex<Vec<SizedAsk>>,
    unwoken: Mutex<Vec<UnwokenAsk>>,
    uncalled: Mutex<Vec<UncalledAsk>>,
    /// Told of the first ask on a failed wake, which waits for the other's word.
    slow: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    limited: Mutex<Vec<LimitedAsk>>,
    unheard: Mutex<Vec<UnheardAsk>>,
    refuses: AtomicBool,
    peek: Mutex<Option<PathBuf>>,
    seen: Mutex<Option<RingState>>,
}

impl Daemon for Notices {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        let notice = SentTo {
            action: None,
            id: id("M-300001"),
            to: Vec::new(),
            unopened: Vec::new(),
            passed_over: Vec::new(),
            draft: None,
            question: None,
            line: None,
        };
        let answer = if route == HandoverRoute::NAME {
            if let Some(peek) = self.peek.lock().unwrap().as_ref() {
                let file: StateFile<RingState> = StateFile::open(peek.clone()).unwrap();
                *self.seen.lock().unwrap() = Some(file.state().clone());
            }
            self.handovers
                .lock()
                .unwrap()
                .push(serde_json::from_str(ask.get()).unwrap());
            to_raw_value(&Reply::Answer(HandedOver {
                notice,
                sent: Vec::new(),
            }))
        } else if route == SizedRoute::NAME {
            self.sized
                .lock()
                .unwrap()
                .push(serde_json::from_str(ask.get()).unwrap());
            to_raw_value(&Reply::Answer(notice))
        } else if route == UnwokenRoute::NAME {
            self.unwoken
                .lock()
                .unwrap()
                .push(serde_json::from_str(ask.get()).unwrap());
            // Taken first: a lock held while this one waits would hold up the next notice.
            let slow = self.slow.lock().unwrap().take();
            if let Some((asked, answers)) = slow {
                asked.send(()).unwrap();
                answers.recv().unwrap();
            }
            to_raw_value(&Reply::Answer(notice))
        } else if route == UncalledRoute::NAME {
            self.uncalled
                .lock()
                .unwrap()
                .push(serde_json::from_str(ask.get()).unwrap());
            to_raw_value(&Reply::Answer(notice))
        } else if route == LimitedRoute::NAME {
            self.limited
                .lock()
                .unwrap()
                .push(serde_json::from_str(ask.get()).unwrap());
            to_raw_value(&Reply::Answer(notice))
        } else if route == UnheardRoute::NAME {
            self.unheard
                .lock()
                .unwrap()
                .push(serde_json::from_str(ask.get()).unwrap());
            to_raw_value(&Reply::Answer(vec![notice]))
        } else {
            panic!("the ringer asked {route}");
        };
        if self.refuses.load(Ordering::SeqCst) {
            return Err(Unanswered::Refused("the daemon refuses".into()));
        }
        Ok(answer.unwrap())
    }
}

/// A ringer over fakes, in a home of its own, whose `ring.json` names the conversation `local_peer` last ran in.
struct Bench {
    home: tempfile::TempDir,
    mail: Mailroom,
    staff: Arc<Roster>,
    machine: Arc<Machine>,
    launch: Arc<Launch>,
    doorbell: Arc<Doorbell>,
    hands: Arc<Hands>,
    notices: Arc<Notices>,
}

impl Bench {
    fn new(staff: Roster, machine: Machine, doorbell: Doorbell) -> Bench {
        let bench = Bench {
            home: tempfile::tempdir().unwrap(),
            mail: Mailroom::default(),
            staff: Arc::new(staff),
            machine: Arc::new(machine),
            launch: Arc::new(Launch::default()),
            doorbell: Arc::new(doorbell),
            hands: Arc::new(Hands::default()),
            notices: Arc::new(Notices::default()),
        };
        fs::create_dir_all(bench.home().watcher()).unwrap();
        bench.starts_from(&resumed(&[PEER]));
        bench
    }

    /// One Claude member, `peer`, whose last record is down.
    fn peer() -> Bench {
        let staff = Roster {
            sessions: BTreeMap::from([("peer".into(), PEER.into())]),
            ..Roster::default()
        };
        let machine = Machine::default();
        machine.left(PEER, CONVERSATION);
        Bench::new(staff, machine, Doorbell::default())
    }

    /// When each bench starts.
    fn now() -> At {
        At::from(Timestamp::from_second(1_797_000_000).unwrap())
    }

    fn home(&self) -> Home {
        Home::at(self.home.path())
    }

    /// `ring.json` as a ringer in `state` saves it.
    fn starts_from(&self, state: &RingState) {
        fs::write(
            RingState::file(&self.home()),
            serde_json::to_vec(state).unwrap(),
        )
        .unwrap();
    }

    /// `ring.json` as the ringer last saved it.
    fn ring(&self) -> RingState {
        let file: StateFile<RingState> =
            StateFile::open(RingState::file(&self.home())).unwrap();
        file.state().clone()
    }

    /// `ring.json` as an earlier ringer left it, with the conversations it named before where `state` names none.
    fn left(&self, state: &RingState) {
        let mut state = state.clone();
        if state.resumed.is_empty() {
            state.resumed = self.ring().resumed;
        }
        let mut file: StateFile<RingState> =
            StateFile::open(RingState::file(&self.home())).unwrap();
        file.save(&state).unwrap();
    }

    fn ringer(&self) -> Ringer {
        Ringer::open(
            &self.home(),
            Ports {
                staff: self.staff.clone(),
                processes: self.machine.clone(),
                waker: self.launch.clone(),
                doorbell: self.doorbell.clone(),
                clock: self.hands.clone(),
                daemon: self.notices.clone(),
            },
        )
        .unwrap()
    }

    /// Ticks once and runs every wake claimed, as the loop does: how each ended.
    fn tick(&self, ringer: &Ringer) -> Vec<(Wake, Ran)> {
        let tick = ringer.tick(self.mail.due().as_ref()).unwrap();
        tick.wakes
            .into_iter()
            .map(|wake| (wake.clone(), ringer.run(&wake, &|| ()).unwrap()))
            .collect()
    }

    fn launched(&self) -> Vec<(String, Vec<MessageId>)> {
        let ran = self.launch.ran.lock().unwrap();
        ran.iter()
            .map(|w| (w.claude.to_string(), w.unread.clone()))
            .collect()
    }
}

/// `test_a_down_recipient_is_resumed_once_per_new_message_and_a_running_one_never`.
#[test]
fn a_down_member_is_woken_once_per_new_message_and_a_live_one_never() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let ran = bench.tick(&ringer);
    assert_eq!(
        ran,
        [(
            Wake {
                member: member(PEER),
                claude: conversation(CONVERSATION),
                empty: false,
                cwd: format!("/work/{CONVERSATION}").into(),
                unread: vec![id("M-200001")],
            },
            Ran::Woke
        )]
    );
    assert_eq!(bench.tick(&ringer), [], "woken once for M-200001");
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false)]);
    bench.tick(&ringer);
    assert_eq!(
        bench.launched(),
        [
            (CONVERSATION.into(), vec![id("M-200001")]),
            (CONVERSATION.into(), vec![id("M-200002")])
        ]
    );
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    bench.mail.owes(
        "peer",
        &[
            ("M-200001", false),
            ("M-200002", false),
            ("M-200003", false),
        ],
    );
    assert_eq!(
        bench.tick(&ringer),
        [],
        "a live session reads its own inbox"
    );
    assert_eq!(
        *bench.doorbell.rung.lock().unwrap(),
        [PEER],
        "and is rung for what it was not rung for"
    );
    assert!(bench.ring().wakes.is_empty());
}

/// A ring counts as heard only once a later turn ends without the plan's limit: a live session idle after a turn the
/// limit ended keeps its rung messages unread when no newer message rings them
/// again. Another session's normal turn end rings it again once; with none, nothing does. A
/// session that is busy, or whose last turn ended well, is not rung again.
#[test]
fn a_session_its_plans_limit_stopped_is_rung_again_when_another_turn_ends() {
    let bench = Bench::peer();
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(*bench.doorbell.rung.lock().unwrap(), [PEER]);
    bench
        .machine
        .limited
        .lock()
        .unwrap()
        .insert(CONVERSATION.to_owned());

    bench.tick(&ringer);
    assert_eq!(
        bench.doorbell.rung.lock().unwrap().len(),
        1,
        "no turn ended since: nothing rings it"
    );

    ringer.serves();
    bench.tick(&ringer);
    assert_eq!(
        *bench.doorbell.rung.lock().unwrap(),
        [PEER, PEER],
        "another turn ended: rung again"
    );
    bench.tick(&ringer);
    assert_eq!(
        bench.doorbell.rung.lock().unwrap().len(),
        2,
        "once per ended turn"
    );

    bench.machine.records.lock().unwrap()[1].status = Some("busy".into());
    ringer.serves();
    bench.tick(&ringer);
    assert_eq!(
        bench.doorbell.rung.lock().unwrap().len(),
        2,
        "a busy session is in a turn"
    );

    bench.machine.records.lock().unwrap()[1].status = None;
    bench.machine.limited.lock().unwrap().clear();
    ringer.serves();
    bench.tick(&ringer);
    assert_eq!(
        bench.doorbell.rung.lock().unwrap().len(),
        2,
        "a turn that ended well heard its ring"
    );
}

/// A member whose wake runs is not claimed again for a message that arrives meanwhile: the running wake reads it.
#[test]
fn a_member_whose_wake_runs_is_not_claimed_again_for_a_new_message() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let first = ringer.tick(bench.mail.due().as_ref()).unwrap();
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(ringer.tick(bench.mail.due().as_ref()).unwrap().wakes, []);
    assert_eq!(
        bench.ring().wakes[&member(PEER)].unread,
        [id("M-200001")],
        "the running wake's claim stands"
    );
    ringer.run(&first.wakes[0], &|| ()).unwrap();
    assert_eq!(
        bench.tick(&ringer)[0].0.unread,
        [id("M-200002")],
        "woken for it once that wake ended"
    );
}

/// Switch check: a message read with `co msg read` leaves `msg.due`, and is never rung or woken for again.
#[test]
fn a_message_read_is_never_rung_or_woken_for_again() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.mail.owes("peer", &[]);
    assert_eq!(bench.tick(&ringer), []);
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    bench.tick(&ringer);
    assert_eq!(bench.launched(), []);
    assert!(bench.doorbell.rung.lock().unwrap().is_empty());
}

/// Switch check: a daemon message to a down session wakes it within the tick that first reads it.
#[test]
fn a_daemon_message_to_a_down_session_wakes_it_within_one_tick() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer), []);
    bench.mail.owes("peer", &[("M-200007", true)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200007")])]
    );
}

/// A record whose process is gone names no conversation: the wake resumes the one the ringer keeps.
#[test]
fn a_wake_resumes_the_kept_conversation_not_a_dead_record_s() {
    let bench = Bench::peer();
    bench.machine.left(PEER, NEWER);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200001")])]
    );
}

/// Breaks: resume the conversation the ringer keeps, and a member runs twice: in the one it left, and in its new one; or
/// keep the new one before it has a transcript, and one failed wake leaves the member without a folder to wake in.
#[test]
fn a_wake_resumes_the_conversation_a_member_began_and_never_the_one_it_left() {
    for (removed, empty) in [(vec![], false), (vec![NEWER], true)] {
        let mut bench = Bench::peer();
        let staff = Arc::get_mut(&mut bench.staff).unwrap();
        staff.cleared.insert(PEER.into(), NEWER.into());
        Arc::get_mut(&mut bench.machine).unwrap().removed =
            removed.iter().map(ToString::to_string).collect();
        let ringer = bench.ringer();
        bench.mail.owes("peer", &[("M-200001", false)]);
        let began_in = if empty { CONVERSATION } else { NEWER };
        let wake = Wake {
            member: member(PEER),
            claude: conversation(NEWER),
            empty,
            cwd: format!("/work/{began_in}").into(),
            unread: vec![id("M-200001")],
        };
        let failed = WakeEnd::Failed("exit 1".into());
        bench
            .launch
            .ends
            .lock()
            .unwrap()
            .push_back(Err(failed.clone()));
        assert_eq!(bench.tick(&ringer), [(wake.clone(), Ran::Ended(failed))]);
        *bench.hands.0.lock().unwrap() = RETRY.as_secs();
        assert_eq!(bench.tick(&ringer), [(wake, Ran::Woke)], "after the wait");
        assert_eq!(bench.ring().resumed[&member(PEER)], conversation(began_in));
    }
}

/// Breaks: go by the folder that the conversation names, and a member whose chat goes on in another one's works in that one's
/// folder.
#[test]
fn a_member_wakes_in_the_folder_of_its_own_chat() {
    let mut bench = Bench::peer();
    let own = PathBuf::from("/work/own");
    Arc::get_mut(&mut bench.staff)
        .unwrap()
        .folders
        .insert(PEER.into(), own.clone());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let ticked = bench.tick(&ringer).into_iter();
    let folders: Vec<_> = ticked.map(|(wake, _)| wake.cwd).collect();
    assert_eq!(folders, [own]);
}

/// A member has a taken row, no process and an unread message while the daemon brings its chat to the conversation of the row.
/// Breaks: wake it before that is there, and the turn keeps the chat in the one that it leaves; or wake it in an empty one, or
/// not at all, afterwards.
#[test]
fn a_member_whose_chat_is_exchanged_is_woken_once_its_next_conversation_is_there() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    let exchanging = |are: &[&str]| {
        let are = are.iter().map(|one| (*one).to_owned()).collect();
        *bench.staff.exchanging.lock().unwrap() = are;
    };
    exchanging(&[PEER]);
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer).len(), 0, "its exchange is under way");
    exchanging(&[]);
    let woken: Vec<_> = bench
        .tick(&ringer)
        .into_iter()
        .map(|(wake, _)| wake.empty)
        .collect();
    assert_eq!(woken, [false]);
}

/// A member whose conversation nothing names is woken by nobody, and named stranded once.
#[test]
fn a_member_with_no_known_conversation_is_not_woken_and_named_once() {
    let bench = Bench::peer();
    bench.starts_from(&RingState::default());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(tick.wakes, []);
    assert_eq!(
        tick.stranded,
        [(member_name("peer"), "no conversation of it is known")]
    );
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap().stranded,
        [],
        "named once per ringer"
    );
    assert_eq!(bench.launched(), []);
}

/// The staff for the session-keyed rings: `peer`'s session, [`PEER`], last ran in [`CONVERSATION`], and `sessions`
/// names each member now.
fn keyed(sessions: &[(&str, &str)]) -> Bench {
    let staff = Roster {
        sessions: sessions
            .iter()
            .map(|(name, session)| ((*name).to_owned(), (*session).to_owned()))
            .collect(),
        ..Roster::default()
    };
    let machine = Machine::default();
    machine.left(PEER, CONVERSATION);
    Bench::new(staff, machine, Doorbell::default())
}

/// A standing name another session took since: the messages kept under the first session wake that session's
/// conversation, never the new one's. Break: the ringer resolving the due's name in its own directory.
#[test]
fn a_name_another_session_took_wakes_the_session_its_messages_are_kept_under() {
    let bench = keyed(&[("peer", "local_new"), ("peer, before", PEER)]);
    let ringer = bench.ringer();
    bench.mail.owes_as("peer", PEER, &[("M-200001", false)]);
    let ran = bench.tick(&ringer);
    assert_eq!(
        ran.iter()
            .map(|(wake, _)| wake.member.clone())
            .collect::<Vec<_>>(),
        [member(PEER)]
    );
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200001")])]
    );
}

/// A member renamed since the daemon labelled it: its messages still wake it. Break: the ringer resolving the due's
/// name, which names nobody now.
#[test]
fn a_renamed_member_is_woken_by_its_session() {
    let bench = keyed(&[("peer-2", PEER)]);
    let ringer = bench.ringer();
    bench.mail.owes_as("peer", PEER, &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200001")])]
    );
}

/// A session the staff names no more is rung and woken by nobody, and named stranded, even while its name names
/// another member. Break: `is_member` answering yes.
#[test]
fn a_session_no_longer_on_the_staff_is_named_stranded() {
    let bench = keyed(&[("peer", "local_new")]);
    let ringer = bench.ringer();
    bench.mail.owes_as("peer", PEER, &[("M-200001", false)]);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(tick.wakes, []);
    assert_eq!(
        tick.stranded,
        [(member_name("peer"), "it has no session on the staff")]
    );
}

/// `test_a_claimed_wake_whose_session_came_up_before_it_ran_launches_nothing`. Break: count its messages as woken for,
/// and a session that ends before it reads them leaves them unread for good.
#[test]
fn a_claimed_wake_whose_session_came_up_before_it_ran_launches_nothing() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    assert_eq!(ringer.run(&tick.wakes[0], &|| ()).unwrap(), Ran::Left(LIVE));
    assert_eq!(bench.launched(), []);
    bench.machine.records.lock().unwrap().clear();
    bench.machine.left(PEER, CONVERSATION);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    let [wake] = tick.wakes.as_slice() else {
        panic!("the session ended before it read the message: {tick:?}");
    };
    assert_eq!(wake.unread, [id("M-200001")]);
}

/// A claude with no host id that runs the member's kept conversation, such as a wake another ringer started, is a live
/// session of the member.
#[test]
fn a_headless_claude_in_the_resumed_conversation_is_a_live_session() {
    let bench = Bench::peer();
    bench.machine.runs(88, None, CONVERSATION);
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(bench.launched(), []);
}

/// `test_a_failed_wake_is_retried_after_the_backoff_and_never_counted_as_delivered`.
#[test]
fn a_failed_wake_is_retried_after_the_wait_and_never_counted_as_woken() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let failed = WakeEnd::Failed("claude exit 1: OAuth session expired".into());
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Err(failed.clone()));
    let (ran, warned) = Warnings::at(Level::WARN, || bench.tick(&ringer));
    assert_eq!(ran[0].1, Ran::Ended(failed));
    assert!(warned.contains("OAuth session expired"), "{warned}");
    assert_eq!(bench.tick(&ringer), [], "not retried inside the wait");
    *bench.hands.0.lock().unwrap() = RETRY.as_secs();
    assert_eq!(bench.tick(&ringer)[0].1, Ran::Woke, "retried after it");
    assert_eq!(bench.launched().len(), 2);
}

/// `test_a_wake_cut_by_a_restart_wakes_its_member_again_at_once`.
#[test]
fn a_cut_wake_wakes_its_member_again_at_once() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let cut = WakeEnd::Cut("its result is unknown".into());
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Err(cut.clone()));
    assert_eq!(bench.tick(&ringer)[0].1, Ran::Ended(cut));
    assert_eq!(bench.tick(&ringer)[0].1, Ran::Woke);
}

/// A member whose turn the app cut waits for `co cut`, not for a wake.
#[test]
fn a_member_whose_turn_the_app_cut_is_not_woken() {
    let staff = Roster {
        sessions: BTreeMap::from([("peer".into(), PEER.into())]),
        ..Roster::default()
    };
    let machine = Machine {
        cut: BTreeSet::from([PEER.to_owned()]),
        ..Machine::default()
    };
    let bench = Bench::new(staff, machine, Doorbell::default());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer), []);
}

/// `test_a_restart_starts_no_wake_beyond_the_limit_and_the_longest_waiting_is_next`: at most WAKES_AT_ONCE wakes run,
/// the member whose oldest message waits longest first.
#[test]
fn no_more_wakes_run_than_the_limit_and_the_longest_waiting_is_first() {
    let names = ["a", "b", "c", "d", "e"];
    let staff = Roster {
        sessions: names
            .iter()
            .map(|n| ((*n).to_owned(), format!("local_{n}")))
            .collect(),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    bench.starts_from(&resumed(&[
        "local_a", "local_b", "local_c", "local_d", "local_e",
    ]));
    let ringer = bench.ringer();
    for (n, name) in names.iter().enumerate() {
        bench
            .mail
            .owes(name, &[(&format!("M-20000{}", 5 - n), false)]);
    }
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    let woken: Vec<&str> = tick.wakes.iter().map(|w| w.member.as_str()).collect();
    assert_eq!(woken.len(), WAKES_AT_ONCE);
    assert_eq!(woken, ["local_e", "local_d", "local_c", "local_b"]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap().wakes,
        [],
        "the next tick waits for a running one to end"
    );
    ringer.run(&tick.wakes[0], &|| ()).unwrap();
    let next: Vec<String> = ringer
        .tick(bench.mail.due().as_ref())
        .unwrap()
        .wakes
        .iter()
        .map(|w| w.member.to_string())
        .collect();
    assert_eq!(next, ["local_a"]);
}

/// A member that is off is neither rung nor woken for the messages left with it, nor counted stranded.
///
/// Break: ring it like the rest, and its launcher starts a turn.
#[test]
fn a_member_that_is_off_is_neither_rung_nor_woken() {
    let staff = Roster {
        sessions: BTreeMap::from([
            ("kimi".into(), "local_kimi".into()),
            ("peer".into(), PEER.into()),
        ]),
        launchers: BTreeSet::from(["local_kimi".to_owned()]),
        off: BTreeSet::from(["local_kimi".to_owned(), PEER.to_owned()]),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    let ringer = bench.ringer();
    bench.mail.owes("kimi", &[("M-200001", true)]);
    bench.mail.owes("peer", &[("M-200002", true)]);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(
        (tick.rung, tick.wakes.len(), tick.stranded.len()),
        (vec![], 0, 0)
    );
}

/// Notices that lay unread too long wake a member whose session is down, all of them once; one that it read since
/// wakes nobody. Break: wake for what prompts alone.
#[test]
fn overdue_notices_wake_a_down_member_once() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.lies("peer", &["M-200001", "M-200002"]);
    let ran = bench.tick(&ringer);
    let woken: Vec<_> = ran.iter().map(|(wake, _)| wake.unread.clone()).collect();
    assert_eq!(woken, [[id("M-200001"), id("M-200002")]]);
    assert_eq!(bench.tick(&ringer), [], "woken once for both");
    bench.mail.lies("peer", &[]);
    assert_eq!(bench.tick(&ringer), [], "it read them");
}

/// An ask wakes its member before any notice does, though each notice is older. Break: order the wakes by age alone.
#[test]
fn an_ask_wakes_before_an_overdue_notice() {
    let names = ["a", "b", "c", "d", "e"];
    let sessions = names.map(|name| (name.to_owned(), format!("local_{name}")));
    let staff = Roster {
        sessions: BTreeMap::from(sessions),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    bench.starts_from(&resumed(&[
        "local_a", "local_b", "local_c", "local_d", "local_e",
    ]));
    for (name, notice) in [
        ("a", "M-200001"),
        ("b", "M-200002"),
        ("c", "M-200003"),
        ("d", "M-200004"),
    ] {
        bench.mail.lies(name, &[notice]);
    }
    bench.mail.owes("e", &[("M-200005", false)]);
    let tick = bench.ringer().tick(bench.mail.due().as_ref()).unwrap();
    let woken: Vec<&str> = tick.wakes.iter().map(|w| w.member.as_str()).collect();
    assert_eq!(woken, ["local_e", "local_a", "local_b", "local_c"]);
}

/// Whoever runs is never rung for an overdue notice, at work or idle, nor is a launcher, and so spends nothing on it.
/// Break: ring it like the rest.
#[test]
fn an_overdue_notice_rings_and_wakes_nobody_who_runs() {
    let staff = Roster {
        sessions: BTreeMap::from([
            ("kimi".into(), "local_kimi".into()),
            ("peer".into(), PEER.into()),
        ]),
        launchers: BTreeSet::from(["local_kimi".to_owned()]),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    let ringer = bench.ringer();
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    bench.mail.lies("kimi", &["M-200001"]);
    bench.mail.lies("peer", &["M-200002"]);
    for (seconds, status) in [(0, Some("busy")), (3600, None), (7200, None)] {
        *bench.hands.0.lock().unwrap() = seconds;
        bench.status(status);
        assert_eq!(bench.tick(&ringer), []);
    }
    assert_eq!(*bench.doorbell.rung.lock().unwrap(), [] as [String; 0]);
    assert!(bench.notices.unheard.lock().unwrap().is_empty());
}

/// An overdue notice leaves a down member alone that is off, at rest or on the staff no more, and an ask still wakes the
/// one at rest, for itself. Breaks: ask nobody whether it takes work; or keep an ask from it too.
#[test]
fn an_overdue_notice_wakes_nobody_who_takes_no_work() {
    let down = |staff: Roster| {
        let machine = Machine::default();
        machine.left(PEER, CONVERSATION);
        let bench = Bench::new(staff, machine, Doorbell::default());
        bench.mail.lies("peer", &["M-200001"]);
        bench
    };
    let peer = || BTreeMap::from([("peer".to_owned(), PEER.to_owned())]);
    let off = down(Roster {
        sessions: peer(),
        off: BTreeSet::from([PEER.to_owned()]),
        ..Roster::default()
    });
    assert_eq!(off.tick(&off.ringer()), []);
    let gone = down(Roster::default());
    let tick = gone.ringer().tick(gone.mail.due().as_ref()).unwrap();
    assert_eq!(tick, Tick::default(), "no line of the log names it");
    let resting = down(Roster {
        sessions: peer(),
        resting: BTreeSet::from([PEER.to_owned()]),
        ..Roster::default()
    });
    let ringer = resting.ringer();
    assert_eq!(resting.tick(&ringer), []);
    resting.mail.owes("peer", &[("M-200002", false)]);
    let ran = resting.tick(&ringer);
    let woken: Vec<_> = ran.iter().map(|(wake, _)| wake.unread.clone()).collect();
    assert_eq!(woken, [[id("M-200002")]]);
}

/// `ring_launchers`: a member in another harness is rung, never woken, for the messages that summon it, once per new
/// set.
#[test]
fn a_launcher_is_rung_once_per_new_summons() {
    let staff = Roster {
        sessions: BTreeMap::from([("kimi".into(), "local_kimi".into())]),
        launchers: BTreeSet::from(["local_kimi".to_owned()]),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    let ringer = bench.ringer();
    bench.mail.owes("kimi", &[("M-200001", false)]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap().rung,
        [],
        "an answer summons no launcher"
    );
    bench
        .mail
        .owes("kimi", &[("M-200001", false), ("M-200002", true)]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap().rung,
        [member("local_kimi")]
    );
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap().rung,
        [],
        "rung once for M-200002"
    );
    bench
        .mail
        .owes("kimi", &[("M-200002", true), ("M-200003", true)]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap().rung,
        [member("local_kimi")],
        "again for a new one"
    );
    assert_eq!(bench.launched(), []);
}

/// A ring nothing listens to is not counted: the next tick rings again, and the log names the member once.
#[test]
fn a_ring_nothing_heard_is_rung_again() {
    let staff = Roster {
        sessions: BTreeMap::from([("kimi".into(), "local_kimi".into())]),
        launchers: BTreeSet::from(["local_kimi".to_owned()]),
        ..Roster::default()
    };
    let doorbell = Doorbell {
        deaf: BTreeSet::from(["local_kimi".to_owned()]),
        ..Doorbell::default()
    };
    let bench = Bench::new(staff, Machine::default(), doorbell);
    let ringer = bench.ringer();
    bench.mail.owes("kimi", &[("M-200002", true)]);
    let (_, told) = Warnings::at(Level::INFO, || {
        ringer.tick(bench.mail.due().as_ref()).unwrap();
        ringer.tick(bench.mail.due().as_ref()).unwrap();
    });
    assert_eq!(bench.doorbell.rung.lock().unwrap().len(), 2);
    assert_eq!(
        told.matches("nothing listens for the ring").count(),
        1,
        "{told}"
    );
}

/// `end_wakes`: under the owner's hold a tick rings and wakes nobody, and ends each wake whose claude runs, asked at
/// the first tick and killed at the first one [`HOLD_GRACE`] or more later, which `next` names: two ticks heard at
/// once, as one append to the staff log can give, kill nothing.
#[test]
fn the_owner_s_hold_ends_the_wakes_that_run_and_starts_none() {
    let bench = Bench::peer();
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    let waking = Waking {
        unread: vec![id("M-200001")],
        claude: conversation(CONVERSATION),
        empty: false,
        cwd: "/work".into(),
        held: false,
        held_at: None,
        pid: Some(4242),
        proc_start: Some("start 4242".into()),
        at: Some(Bench::now()),
        stopped: false,
    };
    let gone = Waking {
        unread: vec![id("M-200002")],
        claude: conversation(NEWER),
        empty: false,
        pid: Some(5151),
        proc_start: Some("x".into()),
        ..waking.clone()
    };
    bench.left(&RingState {
        wakes: BTreeMap::from([(member(PEER), waking), (member("local_gone"), gone)]),
        ..RingState::default()
    });
    let ringer = bench.ringer();
    *bench.staff.hold.lock().unwrap() = true;
    bench.mail.owes("peer", &[("M-200003", false)]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap(),
        Default::default()
    );
    assert_eq!(
        *bench.machine.ended.lock().unwrap(),
        [(4242, false)],
        "asked first; a gone process is left"
    );
    assert!(bench.ring().wakes[&member(PEER)].held);
    ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(
        *bench.machine.ended.lock().unwrap(),
        [(4242, false)],
        "no kill at once"
    );
    let asked = Timestamp::from(Bench::now());
    assert_eq!(ringer.next(), Some(asked + HOLD_GRACE));
    *bench.hands.0.lock().unwrap() = HOLD_GRACE.as_secs();
    ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(
        *bench.machine.ended.lock().unwrap(),
        [(4242, false), (4242, true)],
        "killed once the grace passed"
    );
    assert!(bench.doorbell.rung.lock().unwrap().is_empty());
    assert_eq!(bench.launched(), []);
}

/// A claimed wake launches nothing while the owner's hold stands, and its messages wake the member after the lift.
#[test]
fn a_wake_claimed_before_the_owner_s_hold_launches_nothing() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    *bench.staff.hold.lock().unwrap() = true;
    assert_eq!(
        ringer.run(&tick.wakes[0], &|| ()).unwrap(),
        Ran::Left(&HELD)
    );
    *bench.staff.hold.lock().unwrap() = false;
    assert_eq!(bench.tick(&ringer).len(), 1, "the lift wakes it again");
}

/// With no roster read, whether the owner's hold stands is unknown, so a tick wakes nobody, as Python's tick
/// stops on the roster's error; the next tick that reads it wakes the member.
#[test]
fn a_roster_that_does_not_read_wakes_nobody() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    *bench.staff.unread.lock().unwrap() = true;
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap(),
        Default::default()
    );
    assert_eq!(bench.ring().wakes, BTreeMap::new(), "nothing claimed");
    *bench.staff.unread.lock().unwrap() = false;
    assert_eq!(
        bench.tick(&ringer).len(),
        1,
        "a tick that reads the roster wakes the member"
    );
}

/// With no session records read, whether a member's session runs is unknown, so a tick rings and wakes nobody; the next
/// one that reads them rings the session. Break: take records that do not read for none, and the member is woken beside
/// its session.
#[test]
fn session_records_that_do_not_read_wake_nobody() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.machine.runs(7, Some(PEER), CONVERSATION);
    *bench.machine.unlisted.lock().unwrap() = true;
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap(),
        Tick::default()
    );
    assert_eq!(bench.ring().wakes, BTreeMap::new(), "nothing claimed");
    *bench.machine.unlisted.lock().unwrap() = false;
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!((tick.wakes.len(), tick.rung), (0, vec![member(PEER)]));
}

/// One tick rings, wakes or names stranded every member due, each once, for a message imported into the daemon's log
/// too. Break: leave one member out of the tick.
#[test]
fn one_tick_serves_every_member_due() {
    let staff = Roster {
        sessions: BTreeMap::from([
            ("peer".into(), PEER.into()),
            ("kimi".into(), "local_kimi".into()),
        ]),
        launchers: BTreeSet::from(["local_kimi".to_owned()]),
        ..Roster::default()
    };
    let machine = Machine::default();
    machine.left(PEER, CONVERSATION);
    let bench = Bench::new(staff, machine, Doorbell::default());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-70131", false)]);
    bench.mail.owes("kimi", &[("M-200002", true)]);
    bench.mail.owes("arch-2", &[("M-200003", false)]);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(tick.rung, [member("local_kimi")]);
    assert_eq!(
        tick.wakes
            .iter()
            .map(|wake| &wake.member)
            .collect::<Vec<_>>(),
        [&member(PEER)]
    );
    assert_eq!(
        tick.stranded,
        [(member_name("arch-2"), "it has no session on the staff")]
    );
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap(),
        Tick::default(),
        "each once"
    );
}

/// A tick reads the staff once, and the cuts once a member it would wake is down, however
/// many members are due; at `*` a pass read them once per member, about half a second each on a store of thousands of messages.
#[test]
fn a_tick_reads_the_staff_once_and_the_cuts_once_whatever_its_due_members() {
    let names: Vec<String> = (1..=30).map(|n| format!("dev-{n}")).collect();
    let staff = Roster {
        sessions: names
            .iter()
            .map(|name| (name.clone(), format!("local_{name}")))
            .collect(),
        ..Roster::default()
    };
    let bench = Bench::new(staff, Machine::default(), Doorbell::default());
    let ringer = bench.ringer();
    assert_eq!(
        ringer.tick(Some(&DueSet::default())).unwrap(),
        Tick::default()
    );
    assert_eq!(bench.staff.reads.load(Ordering::SeqCst), 1);
    assert_eq!(
        bench.machine.cuts_read.load(Ordering::SeqCst),
        0,
        "no member down: no cuts read"
    );
    let ids: Vec<String> = (1..=30).map(|n| format!("M-{}", 200_000 + n)).collect();
    for (name, id) in names.iter().zip(&ids) {
        bench.mail.owes(name, &[(id.as_str(), false)]);
    }
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(
        tick.stranded.len(),
        30,
        "each member down came past its cut to its conversation"
    );
    assert_eq!(bench.staff.reads.load(Ordering::SeqCst), 2);
    assert_eq!(bench.machine.cuts_read.load(Ordering::SeqCst), 1);
}

/// With no roster read, a tick ends no running wake either, where the owner's hold would.
#[test]
fn a_roster_that_does_not_read_ends_no_running_wake() {
    let bench = Bench::peer();
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    bench.left(&launched_earlier());
    let ringer = bench.ringer();
    *bench.staff.unread.lock().unwrap() = true;
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap(),
        Default::default()
    );
    assert_eq!(
        *bench.machine.ended.lock().unwrap(),
        [],
        "no running wake ended"
    );
    assert!(
        !bench.ring().wakes[&member(PEER)].held,
        "not marked as held"
    );
}

/// A wake claimed before the roster stopped reading launches nothing, as Python's launch stops on the
/// roster's error.
#[test]
fn a_wake_claimed_before_the_roster_stopped_reading_launches_nothing() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    *bench.staff.unread.lock().unwrap() = true;
    assert_eq!(
        ringer.run(&tick.wakes[0], &|| ()).unwrap(),
        Ran::Left(UNREAD)
    );
    assert_eq!(bench.launched(), []);
}

/// Break: take session records that do not read for none, and the wake starts beside the member's session.
#[test]
fn a_wake_claimed_before_the_session_records_stopped_reading_launches_nothing() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let tick = ringer.tick(bench.mail.due().as_ref()).unwrap();
    *bench.machine.unlisted.lock().unwrap() = true;
    assert_eq!(
        ringer.run(&tick.wakes[0], &|| ()).unwrap(),
        Ran::Left(UNLISTED)
    );
    assert_eq!(bench.launched(), []);
}

/// A wake the hold ended failed because of the hold, not of itself: its member is woken again at the lift, with no
/// wait.
#[test]
fn a_wake_the_hold_ended_is_retried_at_once() {
    let bench = Bench::peer();
    let held = Waking {
        unread: vec![id("M-200001")],
        claude: conversation(CONVERSATION),
        empty: false,
        cwd: "/work".into(),
        held: true,
        held_at: None,
        pid: None,
        proc_start: None,
        at: None,
        stopped: false,
    };
    bench.left(&RingState {
        woken: BTreeMap::from([(member(PEER), vec![id("M-200001")])]),
        wakes: BTreeMap::from([(member(PEER), held)]),
        ..RingState::default()
    });
    let ringer = bench.ringer();
    let wake = Wake {
        member: member(PEER),
        claude: conversation(CONVERSATION),
        empty: false,
        cwd: "/work".into(),
        unread: vec![id("M-200001")],
    };
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Err(WakeEnd::Failed("claude was killed".into())));
    assert!(matches!(
        ringer.run(&wake, &|| ()).unwrap(),
        Ran::Ended(WakeEnd::Failed(_))
    ));
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
}

/// A started wake records its claude's pid and start while it runs, which the hold reads, and drops the wake once it
/// ended.
#[test]
fn a_started_wake_records_its_process_while_it_runs() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    *bench.launch.pid.lock().unwrap() = Some(4242);
    *bench.launch.peek.lock().unwrap() = Some(RingState::file(&bench.home()));
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    bench.tick(&ringer);
    let seen = bench.launch.seen.lock().unwrap().take().unwrap();
    let running = &seen.wakes[&member(PEER)];
    assert_eq!(
        (running.pid, running.proc_start.as_deref(), running.at),
        (Some(4242), Some("start 4242"), Some(Bench::now()))
    );
    let ended = bench.ring();
    assert_eq!(ended.wakes, BTreeMap::new());
    assert_eq!(ended.woken[&member(PEER)], [id("M-200001")]);
}

/// A wake an earlier ringer claimed and never launched, as when launchd restarted it between the claim
/// and the launch, wakes its member again at the next ringer's first tick.
#[test]
fn a_wake_claimed_by_a_ringer_that_stopped_before_its_launch_wakes_its_member_again() {
    let bench = Bench::peer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let claimed = bench.ringer().tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(claimed.wakes.len(), 1);
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200001")])]
    );
    assert_eq!(
        *bench.launch.asked.lock().unwrap(),
        [],
        "no launch, so no transcript to read"
    );
}

/// An earlier ringer's wake whose claude ended while no ringer ran ends as its transcript says: one that answered
/// counts its messages woken.
#[test]
fn an_earlier_ringer_s_wake_that_ended_well_counts_its_messages_woken() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(*bench.launch.asked.lock().unwrap(), [member(PEER)]);
    assert_eq!(bench.ring().wakes, BTreeMap::new());
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false)]);
    let claimed = ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(claimed.wakes[0].unread, [id("M-200002")]);
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap(),
        Default::default(),
        "this ringer's own claim stands"
    );
    assert_eq!(ringer.run(&claimed.wakes[0], &|| ()).unwrap(), Ran::Woke);
    assert_eq!(*bench.launch.asked.lock().unwrap(), [member(PEER)]);
}

/// An earlier ringer's wake that failed waits as a failed wake of this one does.
#[test]
fn an_earlier_ringer_s_wake_that_failed_wakes_its_member_after_the_wait() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    *bench.launch.ended.lock().unwrap() = Some(WakeEnd::Failed("claude exit 1".into()));
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer), []);
    *bench.hands.0.lock().unwrap() = RETRY.as_secs();
    assert_eq!(bench.tick(&ringer)[0].0.unread, [id("M-200001")]);
}

/// An earlier ringer's wake whose claude still runs keeps its member until that claude ends.
#[test]
fn an_earlier_ringer_s_wake_whose_claude_runs_keeps_its_member_until_it_ends() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    let ringer = bench.ringer();
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(*bench.launch.asked.lock().unwrap(), []);
    bench.machine.running.lock().unwrap().clear();
    *bench.launch.ended.lock().unwrap() =
        Some(WakeEnd::Cut("its result is unknown".into()));
    assert_eq!(
        bench.tick(&ringer)[0].0.unread,
        [id("M-200001"), id("M-200002")]
    );
}

/// `ring.json` as a ringer left it mid-wake: `local_peer` woken for one message by claude 4242.
fn launched_earlier() -> RingState {
    RingState {
        woken: BTreeMap::from([(member(PEER), vec![id("M-200001")])]),
        wakes: BTreeMap::from([(
            member(PEER),
            Waking {
                unread: vec![id("M-200001")],
                claude: conversation(CONVERSATION),
                empty: false,
                cwd: "/work".into(),
                held: false,
                held_at: None,
                pid: Some(4242),
                proc_start: Some("start 4242".into()),
                at: Some(Bench::now()),
                stopped: false,
            },
        )]),
        ..RingState::default()
    }
}

/// Python's `take_over`: an earlier ringer's wake whose claude runs past [`WAKE_LIMIT`] is killed, and once it exited
/// it fails as stopped, with no transcript read, so its member waits [`RETRY`].
#[test]
fn an_earlier_ringer_s_wake_past_the_limit_is_killed_and_fails() {
    let bench = Bench::peer();
    let mut earlier = launched_earlier();
    if let Some(waking) = earlier.wakes.get_mut(&member(PEER)) {
        waking.at = Some(
            Bench::now() - (WAKE_LIMIT + SignedDuration::from_secs(1)).unsigned_abs(),
        );
    }
    bench.left(&earlier);
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    let ringer = bench.ringer();
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(4242, true)]);
    assert!(bench.ring().wakes[&member(PEER)].stopped);
    bench.machine.running.lock().unwrap().clear();
    assert_eq!(bench.tick(&ringer), [], "failed: it waits");
    assert_eq!(
        *bench.launch.asked.lock().unwrap(),
        [],
        "a stopped claude printed no result"
    );
    *bench.hands.0.lock().unwrap() = RETRY.as_secs();
    assert_eq!(
        bench.tick(&ringer)[0].0.unread,
        [id("M-200001"), id("M-200002")]
    );
}

/// An earlier ringer's wake whose claude runs within [`WAKE_LIMIT`] is left to run.
#[test]
fn an_earlier_ringer_s_wake_within_the_limit_is_left_to_run() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    *bench.hands.0.lock().unwrap() = WAKE_LIMIT.as_secs() - 1;
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer), []);
    assert_eq!(*bench.machine.ended.lock().unwrap(), []);
}

/// A tick whose save fails keeps none of its claims, so the next tick claims them again.
#[test]
fn a_tick_whose_save_fails_keeps_no_claim() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let watcher = bench.home().watcher();
    fs::set_permissions(&watcher, fs::Permissions::from_mode(0o500)).unwrap();
    let failed = ringer.tick(bench.mail.due().as_ref());
    fs::set_permissions(&watcher, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(failed.is_err());
    assert_eq!(bench.tick(&ringer)[0].0.unread, [id("M-200001")]);
}

/// The kill of a wake past [`WAKE_LIMIT`] is saved before it is sent, as Python's `_update(stopped=True)`
/// comes before its `os.kill`, so a ringer that stops right after still fails that wake rather than waking its member
/// again at once.
#[test]
fn a_kill_past_the_limit_is_saved_before_it_is_sent() {
    let bench = Bench::peer();
    let mut earlier = launched_earlier();
    if let Some(waking) = earlier.wakes.get_mut(&member(PEER)) {
        waking.at = Some(
            Bench::now() - (WAKE_LIMIT + SignedDuration::from_secs(1)).unsigned_abs(),
        );
    }
    bench.left(&earlier);
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    *bench.mail.1.lock().unwrap() = true;
    assert_eq!(
        bench.ringer().tick(bench.mail.due().as_ref()).unwrap(),
        Tick::default()
    );
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(4242, true)]);
    assert!(bench.ring().wakes[&member(PEER)].stopped);
    bench.machine.running.lock().unwrap().clear();
    *bench.mail.1.lock().unwrap() = false;
    bench.mail.owes("peer", &[("M-200001", false)]);
    *bench.launch.ended.lock().unwrap() =
        Some(WakeEnd::Cut("a killed claude printed nothing".into()));
    let ringer = bench.ringer();
    assert_eq!(bench.tick(&ringer), [], "failed as stopped: it waits");
    assert_eq!(*bench.launch.asked.lock().unwrap(), []);
}

/// A kill whose stop cannot be saved waits for a tick that can save it.
#[test]
fn a_kill_whose_stop_cannot_be_saved_waits_for_one_that_can() {
    let bench = Bench::peer();
    let mut earlier = launched_earlier();
    if let Some(waking) = earlier.wakes.get_mut(&member(PEER)) {
        waking.at = Some(
            Bench::now() - (WAKE_LIMIT + SignedDuration::from_secs(1)).unsigned_abs(),
        );
    }
    bench.left(&earlier);
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    let ringer = bench.ringer();
    let watcher = bench.home().watcher();
    fs::set_permissions(&watcher, fs::Permissions::from_mode(0o500)).unwrap();
    let unsaved = ringer.tick(bench.mail.due().as_ref());
    fs::set_permissions(&watcher, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(unsaved.is_err());
    assert_eq!(*bench.machine.ended.lock().unwrap(), []);
    ringer.tick(bench.mail.due().as_ref()).unwrap();
    assert_eq!(*bench.machine.ended.lock().unwrap(), [(4242, true)]);
}

/// An earlier ringer's wake settled by a tick the daemon gave no answer for is saved ended, so the next
/// ringer does not settle it again.
#[test]
fn an_earlier_wake_settled_by_a_tick_with_no_answer_is_saved_ended() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    *bench.mail.1.lock().unwrap() = true;
    assert_eq!(
        bench.ringer().tick(bench.mail.due().as_ref()).unwrap(),
        Tick::default()
    );
    assert_eq!(*bench.launch.asked.lock().unwrap(), [member(PEER)]);
    assert_eq!(bench.ring().wakes, BTreeMap::new());
}

/// A member whose conversation is not known is stranded until a live session of it runs, and once
/// that session ends it is woken in the conversation the session ran.
#[test]
fn a_member_whose_conversation_is_not_known_is_woken_in_the_conversation_its_live_session_ran()
 {
    let bench = Bench::peer();
    bench.starts_from(&RingState::default());
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    let stranded = [(member_name("peer"), "no conversation of it is known")];
    assert_eq!(
        ringer.tick(bench.mail.due().as_ref()).unwrap().stranded,
        stranded
    );
    bench.machine.runs(77, Some(PEER), NEWER);
    assert_eq!(bench.tick(&ringer), [], "rung while it runs");
    assert_eq!(bench.ring().resumed[&member(PEER)], conversation(NEWER));
    bench.machine.running.lock().unwrap().remove(&77);
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(
        bench.launched(),
        [(NEWER.into(), vec![id("M-200001"), id("M-200002")])]
    );
}

/// A member of a plain terminal, whose id is its conversation's, is woken in it once the terminal closed; a terminal of
/// no member is not kept.
#[test]
fn a_member_of_a_terminal_is_woken_in_its_conversation() {
    let bench = keyed(&[("peer", NEWER)]);
    let ringer = bench.ringer();
    bench.machine.runs(77, None, NEWER);
    bench.machine.runs(78, None, CONVERSATION);
    assert_eq!(bench.tick(&ringer), []);
    bench.machine.running.lock().unwrap().remove(&77);
    bench.mail.owes_as("peer", NEWER, &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(bench.launched(), [(NEWER.into(), vec![id("M-200001")])]);
    assert!(!bench.ring().resumed.contains_key(&member(CONVERSATION)));
}

/// A wake that continued in another conversation than the one it resumed leaves that one as its member's last:
/// the next wake resumes it, a ringer started since included.
#[test]
fn a_wake_that_printed_another_conversation_is_followed_by_a_wake_in_that_one() {
    let bench = Bench::peer();
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Ok(Some(conversation(NEWER))));
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(bench.ring().resumed[&member(PEER)], conversation(NEWER));
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(
        bench.tick(&bench.ringer()).len(),
        1,
        "a ringer started since wakes it too"
    );
    assert_eq!(
        bench.launched(),
        [
            (CONVERSATION.into(), vec![id("M-200001")]),
            (NEWER.into(), vec![id("M-200002")])
        ]
    );
}

/// The messages a member was woken for are kept only while they are due to it, so `ring.json` does not grow
/// with every message ever woken for.
#[test]
fn a_message_no_longer_due_is_forgotten_as_woken() {
    let bench = Bench::peer();
    let ringer = bench.ringer();
    bench
        .mail
        .owes("peer", &[("M-200001", false), ("M-200002", false)]);
    assert_eq!(bench.tick(&ringer).len(), 1);
    assert_eq!(
        bench.ring().woken[&member(PEER)],
        [id("M-200001"), id("M-200002")]
    );
    bench.mail.owes("peer", &[("M-200002", false)]);
    assert_eq!(bench.tick(&ringer), [], "woken for it already");
    assert_eq!(bench.ring().woken[&member(PEER)], [id("M-200002")]);
}

/// The loop waits for the first timed rule ahead: a running wake's time limit.
#[test]
fn a_running_wakes_time_limit_is_the_next_timed_rule() {
    let bench = Bench::peer();
    assert_eq!(bench.ringer().next(), None, "nothing timed");
    bench.left(&launched_earlier());
    let started = Timestamp::from(Bench::now());
    assert_eq!(
        bench.ringer().next(),
        Some(started + WAKE_LIMIT),
        "the wake's time limit"
    );
}

/// A failed wake's member is woken again at its retry, which the loop waits for.
#[test]
fn a_failed_wakes_retry_is_the_next_timed_rule() {
    let bench = Bench::peer();
    bench
        .launch
        .ends
        .lock()
        .unwrap()
        .push_back(Err(WakeEnd::Failed("claude exit 1".into())));
    let ringer = bench.ringer();
    bench.mail.owes("peer", &[("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(ringer.next(), Some(Timestamp::from(Bench::now()) + RETRY));
}

/// The loop watches the exit of each wake an earlier ringer left that still runs, by the pid and start it recorded.
#[test]
fn an_earlier_wake_is_adopted_while_its_claude_runs() {
    let bench = Bench::peer();
    bench.left(&launched_earlier());
    assert_eq!(bench.ringer().adopted(), [], "its claude is gone");
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    assert_eq!(bench.ringer().adopted(), [(4242, "start 4242".to_owned())]);
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "a later process".into());
    assert_eq!(bench.ringer().adopted(), [], "a reused pid");
}

/// `msg.due` as the daemon answers it: at once when its log is past the ask's `after`, else at
/// its next append. Each ask is kept.
#[derive(Default)]
struct Appends {
    log: Mutex<(u64, Vec<Due>)>,
    appended: Condvar,
    asks: Mutex<Vec<DueAsk>>,
    asked: Condvar,
}

impl Appends {
    /// Appends one record that makes `name`'s unread prompting messages `ids`.
    fn append(&self, name: &str, ids: &[&str]) {
        let mut log = self.log.lock().unwrap();
        log.0 += 1;
        log.1.retain(|d| d.name.as_str() != name);
        log.1.push(Due {
            name: member_name(name),
            session: member(&format!("local_{name}")),
            ids: ids
                .iter()
                .map(|i| Prompting {
                    id: id(i),
                    summons: false,
                })
                .collect(),
        });
        self.appended.notify_all();
    }

    /// Waits until `n` asks came.
    #[track_caller]
    fn wait_for_asks(&self, n: usize) {
        drop(self.asked.until(&self.asks, |asks| asks.len() >= n));
    }
}

impl Daemon for Appends {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(route, "msg.due");
        let ask: DueAsk = serde_json::from_str(ask.get()).expect("a msg.due ask");
        self.asks.lock().unwrap().push(ask);
        self.asked.notify_all();
        let log = self.log.lock().unwrap();
        let (log, _) = self
            .appended
            .wait_timeout_while(log, deadline, |log| log.0 <= ask.after.0)
            .unwrap();
        let set = DueSet {
            seq: Seq(log.0),
            served: 0,
            due: log.1.clone(),
            overdue: Vec::new(),
            opens: None,
        };
        Ok(to_raw_value(&Reply::Answer(set)).expect("a due set's line"))
    }
}

/// How soon the loop acts on an event it hears, on the slowest machine. One it does not hear costs it the rest of its
/// ask, [`WaitRoute::POLL`].
const HEARD_WITHIN: Duration = Duration::from_secs(30);

/// Waiting for what a stand-in keeps.
trait Until {
    /// What `kept` holds once `came` is true of it; the test fails after [`HEARD_WITHIN`].
    fn until<'k, T: Debug>(
        &self,
        kept: &'k Mutex<T>,
        came: impl Fn(&T) -> bool,
    ) -> MutexGuard<'k, T>;
}

impl Until for Condvar {
    #[track_caller]
    fn until<'k, T: Debug>(
        &self,
        kept: &'k Mutex<T>,
        came: impl Fn(&T) -> bool,
    ) -> MutexGuard<'k, T> {
        let (kept, late) = self
            .wait_timeout_while(kept.lock().unwrap(), HEARD_WITHIN, |kept| !came(kept))
            .unwrap();
        assert!(
            !late.timed_out(),
            "after {HEARD_WITHIN:?} still {:?}",
            *kept
        );
        kept
    }
}

impl Bench {
    /// The loop over this bench's ringer, asking `daemon`, hearing the changes of the staff log.
    fn ringing<D: Daemon + Send + Sync + 'static>(&self, daemon: &Arc<D>) -> Ringing {
        let staff = self.staff_log();
        fs::create_dir_all(staff.parent().unwrap()).unwrap();
        fs::write(&staff, "").unwrap();
        let follow = [staff];
        Ringing::start(
            Arc::new(self.ringer()),
            daemon.clone(),
            self.hands.clone(),
            &follow,
        )
        .unwrap()
    }

    /// Replaces the staff log by a rename over it, as `git checkout` restores it.
    fn staff_saves(&self) {
        let log = self.staff_log();
        fs::write(log.with_extension("new"), "").unwrap();
        fs::rename(log.with_extension("new"), log).unwrap();
    }

    /// Does `change` to the followed files while the loop waits; back once the loop heard it and followed them anew.
    #[track_caller]
    fn heard(&self, change: impl FnOnce()) {
        let before = *self.staff.done.lock().unwrap();
        change();
        drop(
            self.staff
                .ticked
                .until(&self.staff.done, |done| *done > before),
        );
    }

    /// The staff log, where the owner's hold is appended.
    fn staff_log(&self) -> PathBuf {
        self.home
            .path()
            .join("tasks")
            .join("staff")
            .join("events.jsonl")
    }

    /// An earlier ringer's wake of the peer, for one message, whose claude is a real child that runs until killed.
    fn adopts(&self) -> Child {
        let claude = Command::new("sleep").arg("120").spawn().unwrap();
        let pid = claude.id();
        let mut earlier = launched_earlier();
        if let Some(waking) = earlier.wakes.get_mut(&member(PEER)) {
            (waking.pid, waking.proc_start) = (Some(pid), Some(format!("start {pid}")));
        }
        self.left(&earlier);
        self.machine
            .running
            .lock()
            .unwrap()
            .insert(pid, format!("start {pid}"));
        claude
    }
}

/// A loop turning on a thread of its own until stopped.
struct Turning {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Turning {
    fn start(mut ringing: Ringing) -> Turning {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                ringing.turn();
            }
        });
        Turning { stop, thread }
    }

    /// Stops it at the end of its turn, which `heard` gives an event to end.
    fn stop(self, heard: impl FnOnce()) {
        self.stop.store(true, Ordering::SeqCst);
        heard();
        self.thread.join().unwrap();
    }
}

/// Kills `claude` once `daemon` holds `asks` asks, with the bench's record of it; when it was killed.
fn kill_after(
    asks: usize,
    daemon: &Arc<Appends>,
    machine: &Arc<Machine>,
    mut claude: Child,
) -> JoinHandle<Instant> {
    let (daemon, machine) = (daemon.clone(), machine.clone());
    thread::spawn(move || {
        daemon.wait_for_asks(asks);
        machine.running.lock().unwrap().clear();
        claude.kill().unwrap();
        let killed = Instant::now();
        claude.wait().unwrap();
        killed
    })
}

/// `msg.due` refused after its ask waited: the fake clock moves `waited` while the ask is pending, as a long wait
/// does, then the daemon refuses. Each ask is kept.
struct Refuses {
    hands: Arc<Hands>,
    waited: i64,
    asks: Mutex<Vec<DueAsk>>,
}

impl Daemon for Refuses {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(route, "msg.due");
        let ask = serde_json::from_str(ask.get()).expect("a msg.due ask");
        self.asks.lock().unwrap().push(ask);
        *self.hands.0.lock().unwrap() += self.waited;
        Err(Unanswered::Refused("the daemon refuses".into()))
    }
}

/// A due ask refused after a 59 s wait retries [`WaitRoute::POLL`] after the refusal, not after the
/// ask was sent: a turn a minute after the ask went out, one second after its refusal, asks nothing.
#[test]
fn a_refused_due_ask_retries_a_minute_after_the_refusal_not_after_the_ask() {
    let bench = Bench::peer();
    let daemon = Arc::new(Refuses {
        hands: bench.hands.clone(),
        waited: 59,
        asks: Mutex::default(),
    });
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    *bench.hands.0.lock().unwrap() += 1;
    // The second turn waits for the retry; a save of the staff log ends it.
    bench.staff_saves();
    ringing.turn();
    *bench.hands.0.lock().unwrap() += 59;
    ringing.turn();
    // An ask tells when it was made: it waits a minute from then.
    let first = Timestamp::from(Bench::now()) + WaitRoute::POLL;
    let untils: Vec<Timestamp> = daemon
        .asks
        .lock()
        .unwrap()
        .iter()
        .map(|ask| ask.until)
        .collect();
    assert_eq!(
        untils,
        [first, first + Duration::from_secs(59) + WaitRoute::POLL]
    );
}

/// A turn reads the staff once, for its tick: the timed rules it waits by are the ringer's own.
#[test]
fn a_turn_reads_the_staff_once() {
    let bench = Bench::peer();
    // A live member is rung, not woken: a wake reads the hold again on its own thread, at any moment.
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    let before = bench.staff.reads.load(Ordering::SeqCst);
    ringing.turn();
    assert_eq!(bench.staff.reads.load(Ordering::SeqCst) - before, 1);
}

/// The messages a live member heard are kept as a set: the same ids again, reordered or fewer, ring
/// nothing, and one new id rings it again.
#[test]
fn a_live_member_is_rung_again_only_for_an_id_it_has_not_heard() {
    let bench = Bench::peer();
    bench.machine.runs(77, Some(PEER), CONVERSATION);
    let ringer = bench.ringer();
    bench.mail.owes(
        "peer",
        &[
            ("M-200001", false),
            ("M-200002", false),
            ("M-200003", false),
        ],
    );
    bench.tick(&ringer);
    assert_eq!(*bench.doorbell.rung.lock().unwrap(), [PEER]);
    bench
        .mail
        .owes("peer", &[("M-200003", false), ("M-200001", false)]);
    bench.tick(&ringer);
    assert_eq!(
        bench.doorbell.rung.lock().unwrap().len(),
        1,
        "a reordered subset was heard"
    );
    bench.mail.owes(
        "peer",
        &[
            ("M-200003", false),
            ("M-200001", false),
            ("M-200004", false),
        ],
    );
    bench.tick(&ringer);
    assert_eq!(
        *bench.doorbell.rung.lock().unwrap(),
        [PEER, PEER],
        "one new id"
    );
}

/// An append the daemon answers wakes the loop, and a down member is woken for it.
#[test]
fn an_append_wakes_the_loop() {
    let bench = Bench::peer();
    let daemon = Arc::new(Appends::default());
    let mut ringing = bench.ringing(&daemon);
    let appender = thread::spawn(move || {
        daemon.wait_for_asks(1);
        daemon.append("peer", &["M-200001"]);
        Instant::now()
    });
    ringing.turn();
    let heard = Instant::now();
    assert!(heard.duration_since(appender.join().unwrap()) < HEARD_WITHIN);
    ringing.turn();
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200001")])]
    );
}

/// A rename over the staff log wakes the loop, with no append: a member the owner's hold
/// kept is woken once the log no longer holds it.
#[test]
fn a_staff_log_rename_wakes_the_loop() {
    let bench = Bench::peer();
    *bench.staff.hold.lock().unwrap() = true;
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    assert_eq!(bench.launched(), [], "held");
    let saver = {
        let (staff, log) = (bench.staff.clone(), bench.staff_log());
        thread::spawn(move || {
            daemon.wait_for_asks(2);
            *staff.hold.lock().unwrap() = false;
            fs::write(log.with_extension("new"), "").unwrap();
            fs::rename(log.with_extension("new"), log).unwrap();
            Instant::now()
        })
    };
    ringing.turn();
    let heard = Instant::now();
    assert!(heard.duration_since(saver.join().unwrap()) < HEARD_WITHIN);
    ringing.turn();
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200001")])]
    );
}

/// A staff log missing when the loop starts is heard once it is written, as its folder is followed
/// while it is missing: the member a hold kept is woken at the lift.
#[test]
fn a_staff_log_written_after_the_start_wakes_its_member() {
    let bench = Bench::peer();
    *bench.staff.hold.lock().unwrap() = true;
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let ringing = bench.ringing(&daemon);
    fs::remove_file(bench.staff_log()).unwrap();
    let turning = Turning::start(ringing);
    daemon.wait_for_asks(2);
    assert_eq!(bench.launched(), [], "held");
    *bench.staff.hold.lock().unwrap() = false;
    bench.staff_saves();
    drop(
        bench
            .launch
            .runs
            .until(&bench.launch.ran, |ran| !ran.is_empty()),
    );
    turning.stop(|| bench.staff_saves());
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200001")])]
    );
}

/// The staff log removed and written again, as `git checkout` restores it after a cut write, is followed
/// again, so a hold appended after it still asks a running wake to end.
#[test]
fn a_staff_log_written_again_is_followed_again() {
    let bench = Bench::peer();
    let mut claude = bench.adopts();
    let pid = claude.id();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let turning = Turning::start(bench.ringing(&daemon));
    daemon.wait_for_asks(2);
    let log = bench.staff_log();
    bench.heard(|| fs::remove_file(&log).unwrap());
    bench.heard(|| fs::write(&log, "").unwrap());
    *bench.staff.hold.lock().unwrap() = true;
    let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
    writeln!(file, "{}", *HELD_LINE).unwrap();
    let machine = &bench.machine;
    let ended = machine
        .ends
        .until(&machine.ended, |ended| !ended.is_empty())
        .clone();
    turning.stop(|| bench.staff_saves());
    claude.kill().unwrap();
    claude.wait().unwrap();
    assert_eq!(ended, [(pid, false)], "asked to end");
}

/// A line appended to a staff log written anew, while the tick that heard the writing runs, is heard. Break: follow the
/// files after the tick, and the line waits for the next event, up to a minute.
#[test]
fn a_line_appended_during_the_tick_of_a_new_staff_log_is_heard() {
    let bench = Bench::peer();
    let daemon = Arc::new(Appends::default());
    let turning = Turning::start(bench.ringing(&daemon));
    daemon.wait_for_asks(1);
    let log = bench.staff_log();
    // A rename is one event, so no second tick of it runs what the next one is given.
    bench.heard(|| fs::rename(&log, bench.home.path().join("old")).unwrap());
    let (tell, told) = mpsc::channel();
    let append = {
        let (staff, log) = (bench.staff.clone(), log.clone());
        move || {
            *staff.meanwhile.lock().unwrap() =
                Some(Box::new(move || tell.send(()).unwrap()));
            let mut file = fs::OpenOptions::new().append(true).open(log).unwrap();
            writeln!(file, "{}", *HELD_LINE).unwrap();
        }
    };
    *bench.staff.meanwhile.lock().unwrap() = Some(Box::new(append));
    fs::write(&log, "").unwrap();
    told.recv_timeout(HEARD_WITHIN).expect("the line is heard");
    turning.stop(|| bench.staff_saves());
}

/// The events heard during a tick cost one more tick, not one each: a burst of saves of a followed file
/// costs a tick, and a tick reads the tasks for each due member.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "nothing tells that a save is queued, or that no tick is left"
)]
fn a_burst_heard_during_a_tick_costs_one_more_tick() {
    let bench = Bench::peer();
    let daemon = Arc::new(Appends::default());
    let turning = Turning::start(bench.ringing(&daemon));
    daemon.wait_for_asks(1);
    // A tick reads the hold, so it lasts until the test lets go of it, however long the saves take.
    let hold = bench.staff.hold.lock().unwrap();
    let (ticks, ticking) = mpsc::channel();
    *bench.staff.meanwhile.lock().unwrap() =
        Some(Box::new(move || ticks.send(()).unwrap()));
    bench.staff_saves();
    ticking.recv_timeout(HEARD_WITHIN).expect("a tick");
    for _ in 0..20 {
        bench.staff_saves();
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(500));
    drop(hold);
    thread::sleep(Duration::from_millis(500));
    let ticks = bench.staff.ticks.load(Ordering::SeqCst);
    turning.stop(|| bench.staff_saves());
    assert!(ticks <= 2, "{ticks} ticks");
}

/// A `msg.due` answer heard behind another event during a tick is applied by the next one: its member is
/// woken, and the loop asks again.
#[test]
fn a_due_answer_heard_in_a_burst_is_applied() {
    let bench = Arc::new(Bench::peer());
    let daemon = Arc::new(Appends::default());
    let turning = Turning::start(bench.ringing(&daemon));
    daemon.wait_for_asks(1);
    let burst = {
        let (bench, daemon) = (bench.clone(), daemon.clone());
        // The tick leaves each event time to be queued; one that comes later is heard by a later turn, and the member is
        // woken all the same.
        #[expect(
            clippy::disallowed_methods,
            reason = "nothing tells that an event is queued"
        )]
        move || {
            bench.staff_saves();
            thread::sleep(Duration::from_millis(100));
            daemon.append("peer", &["M-200001"]);
            thread::sleep(Duration::from_millis(100));
        }
    };
    *bench.staff.meanwhile.lock().unwrap() = Some(Box::new(burst));
    bench.staff_saves();
    drop(
        bench
            .launch
            .runs
            .until(&bench.launch.ran, |ran| !ran.is_empty()),
    );
    daemon.wait_for_asks(2);
    turning.stop(|| bench.staff_saves());
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200001")])]
    );
}

/// The owner's hold, appended to the staff log while a wake runs, asks that wake to end, with no append and
/// no wake's end: the loop hears the staff log.
#[test]
fn a_hold_appended_while_a_wake_runs_ends_it() {
    let bench = Bench::peer();
    let mut claude = bench.adopts();
    let pid = claude.id();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    assert_eq!(bench.ring().wakes.len(), 1, "it runs");
    let holder = {
        let (staff, log) = (bench.staff.clone(), bench.staff_log());
        thread::spawn(move || {
            daemon.wait_for_asks(2);
            *staff.hold.lock().unwrap() = true;
            let mut file = fs::OpenOptions::new().append(true).open(log).unwrap();
            writeln!(file, "{}", *HELD_LINE).unwrap();
            Instant::now()
        })
    };
    ringing.turn();
    let heard = Instant::now();
    assert!(heard.duration_since(holder.join().unwrap()) < HEARD_WITHIN);
    assert_eq!(
        *bench.machine.ended.lock().unwrap(),
        [(pid, false)],
        "asked to end"
    );
    claude.kill().unwrap();
    claude.wait().unwrap();
}

/// The owner's hold, appended after a wake's claude started and before its pid is saved, asks that wake to end: the
/// saved pid ticks the loop. Break: send no `Launched` event.
#[test]
fn a_hold_right_before_a_wakes_pid_is_saved_ends_it() {
    let bench = Bench::peer();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    let (appended, held) = mpsc::channel();
    let (save, saves) = mpsc::channel();
    let (over, ends) = mpsc::channel::<()>();
    let before = {
        let (staff, machine, log) = (
            bench.staff.clone(),
            bench.machine.clone(),
            bench.staff_log(),
        );
        move || {
            machine
                .running
                .lock()
                .unwrap()
                .insert(4242, "start 4242".into());
            *staff.hold.lock().unwrap() = true;
            let mut file = fs::OpenOptions::new().append(true).open(log).unwrap();
            file.write_all(format!("{}\n", *HELD_LINE).as_bytes())
                .unwrap();
            appended.send(()).unwrap();
            saves.recv_timeout(HEARD_WITHIN).unwrap();
        }
    };
    *bench.launch.pid.lock().unwrap() = Some(4242);
    *bench.launch.before.lock().unwrap() = Some(Box::new(before));
    // A claude no one asks to end ends by itself, which gives the turn below its event.
    *bench.launch.meanwhile.lock().unwrap() = Some(Box::new(move || {
        ends.recv_timeout(HEARD_WITHIN).ok();
    }));
    ringing.turn();
    held.recv_timeout(HEARD_WITHIN).unwrap();
    ringing.turn();
    assert!(
        bench.machine.ended.lock().unwrap().is_empty(),
        "no pid is known yet"
    );
    let saved = Instant::now();
    save.send(()).unwrap();
    // macOS may tell of one append twice, as grown and as written, so a turn here may be the log's once more.
    while bench.machine.ended.lock().unwrap().is_empty() && saved.elapsed() < HEARD_WITHIN
    {
        ringing.turn();
    }
    assert_eq!(
        *bench.machine.ended.lock().unwrap(),
        [(4242, false)],
        "asked to end"
    );
    assert!(saved.elapsed() < HEARD_WITHIN, "it ended by itself");
    over.send(()).unwrap();
}

/// A timed rule whose instant came between two ticks is due now, and once a tick answered it, it is no more. Break:
/// leave out the times before now.
#[test]
fn a_time_that_came_since_the_last_tick_is_due_now() {
    let bench = Bench::peer();
    bench
        .machine
        .running
        .lock()
        .unwrap()
        .insert(4242, "start 4242".into());
    bench.left(&launched_earlier());
    let ringer = bench.ringer();
    *bench.staff.hold.lock().unwrap() = true;
    let started = Timestamp::from(Bench::now());
    ringer.tick(None).unwrap();
    *bench.hands.0.lock().unwrap() = HOLD_GRACE.as_secs() - 1;
    ringer.tick(None).unwrap();
    *bench.hands.0.lock().unwrap() = HOLD_GRACE.as_secs() + 1;
    assert_eq!(ringer.next(), Some(started + HOLD_GRACE), "the kill");
    ringer.tick(None).unwrap();
    assert_eq!(
        *bench.machine.ended.lock().unwrap(),
        [(4242, false), (4242, true)]
    );
    assert_eq!(
        ringer.next(),
        Some(started + WAKE_LIMIT),
        "the kill is behind"
    );
}

/// A hold as `co hold` appends it to the staff log.
static HELD_LINE: LazyLock<String> =
    LazyLock::new(|| held("2026-12-18T05:30:00+00:00", "u-1", "stop all"));

/// The exit of a wake an earlier ringer left settles it.
#[test]
fn an_adopted_wakes_exit_settles_it() {
    let bench = Bench::peer();
    let claude = bench.adopts();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001"]);
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    assert_eq!(bench.ring().wakes.len(), 1, "it runs");
    let killer = kill_after(2, &daemon, &bench.machine, claude);
    ringing.turn();
    let heard = Instant::now();
    assert!(heard.duration_since(killer.join().unwrap()) < HEARD_WITHIN);
    assert_eq!(bench.ring().wakes, BTreeMap::new(), "settled");
}

/// With no append, the loop keeps one ask waiting, for at most [`WaitRoute::POLL`], however many other
/// events it hears meanwhile: here an earlier wake's exit, then the end of the wake that exit let start. The next ask
/// after the answer is past it.
#[test]
fn with_no_append_the_loop_keeps_one_ask_of_at_most_a_minute() {
    let bench = Bench::peer();
    let claude = bench.adopts();
    let daemon = Arc::new(Appends::default());
    daemon.append("peer", &["M-200001", "M-200002"]);
    let mut ringing = bench.ringing(&daemon);
    ringing.turn();
    let killer = kill_after(2, &daemon, &bench.machine, claude);
    ringing.turn();
    killer.join().unwrap();
    ringing.turn();
    assert_eq!(
        bench.launched(),
        [(CONVERSATION.into(), vec![id("M-200002")])]
    );
    let asks = daemon.asks.lock().unwrap().clone();
    let now = Timestamp::from(Bench::now());
    let minute = now + WaitRoute::POLL;
    assert_eq!(
        asks,
        [
            DueAsk {
                after: Seq(0),
                served: 0,
                until: minute
            },
            DueAsk {
                after: Seq(1),
                served: 0,
                until: minute
            }
        ]
    );
    daemon.append("peer", &["M-200003"]);
    ringing.turn();
    let releaser = {
        let daemon = daemon.clone();
        thread::spawn(move || {
            daemon.wait_for_asks(3);
            daemon.append("peer", &["M-200004"]);
        })
    };
    ringing.turn();
    releaser.join().unwrap();
    let after: Vec<Seq> = daemon
        .asks
        .lock()
        .unwrap()
        .iter()
        .map(|ask| ask.after)
        .take(3)
        .collect();
    assert_eq!(
        after,
        [Seq(0), Seq(1), Seq(2)],
        "no ask queued behind the one waiting"
    );
}

/// Break: count a member as reached by the conversation kept for it alone, and one whose transcript is gone is; take
/// session records that do not read for none, and one whose session runs is not.
#[test]
fn a_member_is_reached_by_a_running_session_or_a_conversation_a_wake_can_resume() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let ringer = folder.path().join("ring.json");
    fs::write(&ringer, serde_json::to_vec(&resumed(&[PEER])).unwrap())
        .expect("the ringer's state");
    let reached = |machine: Machine, member: &str| {
        let wakeable = Wakeable {
            processes: Arc::new(machine),
            ringer: ringer.clone(),
        };
        let look = wakeable.look();
        look(member)
    };
    let removed = || Machine {
        removed: BTreeSet::from([CONVERSATION.to_owned()]),
        ..Machine::default()
    };
    assert!(reached(Machine::default(), PEER), "a wake resumes it");
    assert!(!reached(removed(), PEER), "its transcript is gone");
    let running = removed();
    running.runs(7, Some(PEER), NEWER);
    assert!(reached(running, PEER), "its session runs");
    let unread = removed();
    *unread.unlisted.lock().unwrap() = true;
    assert!(
        reached(unread, PEER),
        "whether its session runs is not known"
    );
    let ended = removed();
    ended.left(PEER, NEWER);
    assert!(!reached(ended, PEER), "its session ended");
    assert!(
        !reached(Machine::default(), "local_other"),
        "no conversation of it is kept"
    );
}
