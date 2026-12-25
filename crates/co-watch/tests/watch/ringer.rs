//! The ringer over fakes of all it asks: the staff, the machine, a launch, the doorbell, the clock and the daemon.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use co_core::daemon::{Daemon, Reply, Unanswered};
use co_core::{At, Clock, CompanySession, Home, SessionRecord, SessionRecords, Sessions, SessionsError};
use co_fixtures::member_name;
use co_fixtures::staff::held;
use co_messages::envelope::{
    Due, HandedOver, HandoverAsk, HandoverRoute, LimitedAsk, LimitedRoute, MessageId, Prompting, SentTo, SizedAsk,
    SizedRoute, UnheardAsk, UnheardRoute,
};
use co_messages::messages::Ring;
use co_session::session::SessionId;
use co_watch::ring::{
    Cuts, Ports, Processes, Ran, RingState, Ringer, Staff, Staffed, Tick, Wake, WakeEnd, Waker, Waking,
};
use co_watch::state::StateFile;
use jiff::{SignedDuration, Timestamp};
use serde_json::value::{RawValue, to_raw_value};

use crate::ring::{conversation, member};

mod conversation;
mod due;
mod earlier;
mod hold;
mod idle;
mod notices;
mod turns;
mod unread;
mod wake;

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
struct Mailroom(Mutex<Vec<Due>>, Mutex<bool>);

impl Mailroom {
    /// `name`'s unread prompting messages are `ids`, each `(id, summons)`, kept under the session `local_<name>`.
    fn owes(&self, name: &str, ids: &[(&str, bool)]) {
        self.owes_as(name, &format!("local_{name}"), ids);
    }

    /// The unread prompting messages kept under `session` are `ids`, each `(id, summons)`, the daemon labelling that
    /// session `name`. With no `ids` it is not listed, as the daemon lists no member with nothing due.
    fn owes_as(&self, name: &str, session: &str, ids: &[(&str, bool)]) {
        let mut due = self.0.lock().unwrap();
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
}

impl Mailroom {
    /// The due set the daemon's last answer gave, none while it is down.
    fn due(&self) -> Option<Vec<Due>> {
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

impl Roster {
    /// One member, `kimi`, of another harness: it is rung, never woken.
    fn launcher() -> Roster {
        Roster {
            sessions: BTreeMap::from([("kimi".into(), "local_kimi".into())]),
            launchers: BTreeSet::from(["local_kimi".to_owned()]),
            ..Roster::default()
        }
    }
}

impl Machine {
    /// The process `pid` runs.
    fn starts(&self, pid: u32) {
        self.running.lock().unwrap().insert(pid, format!("start {pid}"));
    }

    /// A live process `pid` runs `conversation`, recorded under `host` when the app started it.
    fn runs(&self, pid: u32, host: Option<&str>, conversation: &str) {
        self.starts(pid);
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
        (!self.removed.contains(&conversation)).then(|| PathBuf::from(format!("/work/{conversation}")))
    }

    fn limited(&self, conversation: &SessionId) -> bool {
        self.limited.lock().unwrap().contains(&conversation.to_string())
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
        self.ended.lock().unwrap().clone().map_or(Ok(continued), Err)
    }

    fn context(&self, _member: &CompanySession) -> Option<u64> {
        self.sizes.lock().unwrap().pop_front().flatten()
    }
}

/// The doorbell: each session rung, and the sessions nothing listens on.
#[derive(Default)]
struct Doorbell {
    rung: Mutex<Vec<String>>,
    deaf: BTreeSet<String>,
}

impl Ring for Doorbell {
    fn ring(&self, session: &CompanySession) -> bool {
        self.rung.lock().unwrap().push(session.as_str().to_owned());
        !self.deaf.contains(session.as_str())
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
    limited: Mutex<Vec<LimitedAsk>>,
    unheard: Mutex<Vec<UnheardAsk>>,
    refuses: AtomicBool,
    peek: Mutex<Option<PathBuf>>,
    seen: Mutex<Option<RingState>>,
}

impl Daemon for Notices {
    fn ask_line(&self, route: &str, ask: &RawValue, _deadline: Duration) -> Result<Box<RawValue>, Unanswered> {
        let notice = SentTo {
            id: id("M-300001"),
            to: Vec::new(),
            unopened: Vec::new(),
            passed_over: Vec::new(),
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
        fs::write(RingState::file(&self.home()), serde_json::to_vec(state).unwrap()).unwrap();
    }

    /// `ring.json` as the ringer last saved it.
    fn ring(&self) -> RingState {
        let file: StateFile<RingState> = StateFile::open(RingState::file(&self.home())).unwrap();
        file.state().clone()
    }

    /// `ring.json` as an earlier ringer left it, with the conversations it named before where `state` names none.
    fn left(&self, state: &RingState) {
        let mut state = state.clone();
        if state.resumed.is_empty() {
            state.resumed = self.ring().resumed;
        }
        let mut file: StateFile<RingState> = StateFile::open(RingState::file(&self.home())).unwrap();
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

    /// Ticks once for the messages due, and runs none of the wakes it claims.
    fn claims(&self, ringer: &Ringer) -> Tick {
        ringer.tick(self.mail.due().as_deref()).unwrap()
    }

    /// Ticks once and runs every wake claimed, as the loop does: how each ended.
    fn tick(&self, ringer: &Ringer) -> Vec<(Wake, Ran)> {
        let tick = self.claims(ringer);
        tick.wakes
            .into_iter()
            .map(|wake| (wake.clone(), ringer.run(&wake, &|| ()).unwrap()))
            .collect()
    }

    fn launched(&self) -> Vec<(String, Vec<MessageId>)> {
        let ran = self.launch.ran.lock().unwrap();
        ran.iter().map(|w| (w.claude.to_string(), w.unread.clone())).collect()
    }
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

/// `ring.json` as a ringer left it mid-wake: `local_peer` woken for one message by claude 4242.
fn launched_earlier() -> RingState {
    RingState {
        woken: BTreeMap::from([(member(PEER), vec![id("M-200001")])]),
        wakes: BTreeMap::from([(
            member(PEER),
            Waking {
                unread: vec![id("M-200001")],
                claude: conversation(CONVERSATION),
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
