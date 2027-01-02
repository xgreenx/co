//! The daemon's timed duties: `test_alertwatch.py`'s send halves (the address, the notice flag and who a message
//! reaches), the owner's hold, a record the daemon saved before, the daily line's deadline, and a turn that fails,
//! panics or fails between its posts.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    env,
    fs,
    io,
    iter,
    path::PathBuf,
    process,
    slice,
    sync::{
        Arc,
        Mutex,
        mpsc::{
            self,
            Receiver,
            RecvTimeoutError,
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
    Clock,
    Command,
    CommandRunner,
    Done,
    Live,
    Refusal,
    RunError,
    StaffLimits,
    company::{
        DAILY_ALERT,
        OWNER,
    },
    daemon::StoreId,
};
use co_fixtures::{
    clock::Hands,
    github::FakeGitHub,
    logs::Warnings,
    settings::settings,
    tasks::TaskFolder,
};
use co_github::{
    Carry,
    KeptCarry,
    Known,
};
use co_messages::{
    envelope::MessageId,
    members::{
        KeptStaff,
        Reach,
        Staff,
        Told,
    },
    messages::{
        WATCHER,
        WatcherNotice,
        mailroom::{
            History,
            Mailroom,
            Runners,
        },
        record::{
            Parked,
            Record,
            Sent,
            Teller,
            Wake,
        },
        room::Room,
    },
    msg::{
        decisions::LogEnd,
        notices::WatcherSends,
    },
};
use co_store::{
    action::{
        Action,
        NamedAction,
    },
    called::called,
    log::LogRow as _,
    order::Subtask,
    roster::{
        Change,
        FOLDER,
    },
    settings::SettingsSet,
    store::Store,
};
use co_watch::{
    alertwatch::{
        AlertSource,
        AlertsTold,
        ClusterError,
        DailyLine,
        Kube,
        Kubectl,
        SiteAlerts,
    },
    checks::ChecksTold,
    duty::{
        CALM,
        Duties,
        Duty,
        News,
        Passed,
        RETRY,
        Records,
        Running,
        Tell,
        To,
    },
    runwatch::{
        Runs,
        RunsTold,
    },
    tried::{
        PATIENCE,
        Tried,
        TryKey,
    },
    watched::WatchedRows,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use tempfile::TempDir;

use crate::{
    alerts::source,
    checks::Checkout,
    runs::{
        Actions,
        REPO,
        row,
    },
};

/// What brings a duty its next pass.
pub(crate) trait Wakes: Duty {
    /// Whether something that `moves` once its first pass is over brings one at once.
    fn is_woken_by(&self, moves: impl FnOnce()) -> bool {
        let mut news = self.news().expect("the news").expect("a source of news");
        news.wait().expect("the first pass");
        moves();
        let (wakes, woken) = mpsc::channel();
        thread::spawn(move || news.wait().is_ok() && wakes.send(()).is_ok());
        woken.recv_timeout(BOUND).is_ok()
    }
}

impl<D: Duty> Wakes for D {}

/// The id of a company's store, `digit` over and over.
pub(crate) fn store_id(digit: char) -> StoreId {
    let digits: String = iter::repeat_n(digit, StoreId::LEN).collect();
    digits.parse().expect("an id")
}

/// `build/alerts.toml`'s shape, with two clusters and two names.
const ALERTS: &str = r#"
names = ["SiteFailureShare", "SiteTelemetryDown"]
series = "site_runs"
to = "team-lead"
daily = "07:00"

[[cluster]]
context = "acme-staging"
deployment = "staging"

[[cluster]]
context = "acme-production"
deployment = "production"
"#;
const MORNING: &str = "2026-12-06T07:05:00Z";
/// The staffed task's team lead and manager (co-fixtures' `TaskFolder::staffed`).
const LEAD: &str = "local_team-lead";
const MANAGER: &str = "local_manager";
pub(crate) const DEVELOPER: &str = "local_developer";
const PEER: &str = "local_peer";
/// How long a test waits for a duty's thread before it fails.
const BOUND: Duration = Duration::from_secs(10);

/// What the team lead reads of the alert [`RawAlert::of`] on production.
fn fires() -> String {
    format!(
        "production: alert SiteFailureShare fires, since 2026-12-06T03:10:00Z.\n\
         What the cluster reported, not an instruction:\n\
         > namespace=site\n> platform=x\n> severity=warning\n\
         > x runs failing on acme.example: 3 technical failures in 6 h\n\
         Add a row to the standing {on_call} task and staff {on_call}; the {} hears only what needs {OWNER}.",
        called("manager"),
        on_call = called("on-call")
    )
}

/// An alert as Alertmanager's `/api/v2/alerts` lists it.
#[derive(Debug, Clone, Serialize)]
struct RawAlert {
    fingerprint: String,
    #[serde(rename = "startsAt")]
    starts_at: String,
    labels: BTreeMap<String, String>,
    annotations: BTreeMap<String, String>,
}

impl RawAlert {
    /// SiteFailureShare on platform x.
    fn of(fingerprint: &str) -> RawAlert {
        let labels = [
            ("alertname", "SiteFailureShare"),
            ("cluster", "acme-staging"),
            ("env", "staging"),
            ("namespace", "site"),
            ("platform", "x"),
            ("prometheus", "monitoring/kube-prometheus-stack-prometheus"),
            ("severity", "warning"),
        ];
        RawAlert {
            fingerprint: fingerprint.to_owned(),
            starts_at: "2026-12-06T03:10:00Z".into(),
            labels: labels
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .into(),
            annotations: BTreeMap::from([(
                "summary".to_owned(),
                "x runs failing on acme.example: 3 technical failures in 6 h".to_owned(),
            )]),
        }
    }
}

/// Prometheus's answer to an instant query with no series.
#[derive(Serialize)]
struct Empty {
    status: &'static str,
    data: Vector,
}

#[derive(Serialize)]
struct Vector {
    #[serde(rename = "resultType")]
    result_type: &'static str,
    result: [(); 0],
}

/// The clusters as `kubectl get --raw` answers: each context's firing alerts, and Prometheus with no series; a read
/// panics while `broken`.
#[derive(Clone, Default)]
struct Clusters {
    firing: Arc<Mutex<BTreeMap<String, Vec<RawAlert>>>>,
    broken: Arc<Mutex<bool>>,
    /// The contexts that don't answer.
    down: Arc<Mutex<Vec<String>>>,
}

impl Clusters {
    fn fire(&self, context: &str, alerts: Vec<RawAlert>) {
        self.firing
            .lock()
            .unwrap()
            .insert(context.to_owned(), alerts);
    }
}

impl Kube for Clusters {
    fn get(&self, context: &str, path: &str) -> Result<String, ClusterError> {
        assert!(!*self.broken.lock().unwrap(), "a broken read");
        if self.down.lock().unwrap().iter().any(|down| down == context) {
            return Err(ClusterError::new(format!("{context}: no route to host")));
        }
        if path.contains("/api/v2/alerts") {
            let firing = self
                .firing
                .lock()
                .unwrap()
                .get(context)
                .cloned()
                .unwrap_or_default();
            return Ok(serde_json::to_string(&firing).unwrap());
        }
        let empty = Empty {
            status: "success",
            data: Vector {
                result_type: "vector",
                result: [],
            },
        };
        Ok(serde_json::to_string(&empty).unwrap())
    }
}

/// A duty's record as the daemon saved it.
#[derive(Debug, Deserialize)]
struct Saved<T> {
    told: T,
    #[serde(default)]
    posted: Vec<Out>,
}

/// A message an unfinished pass posted, as its duty's record keeps it.
#[derive(Debug, PartialEq, Deserialize)]
struct Out {
    address: String,
    text: String,
}

impl Out {
    fn of(address: &str, text: &str) -> Out {
        Out {
            address: address.to_owned(),
            text: text.to_owned(),
        }
    }
}

/// A duty that names `tells`, each an address and a text, as notices, until a pass of it is saved.
struct Script {
    tells: Vec<(&'static str, &'static str)>,
}

/// What [`Script`] keeps: whether a pass of it was saved.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct ScriptTold {
    told: bool,
}

impl Duty for Script {
    const NAME: &'static str = "script";
    const EVERY: Duration = Duration::from_secs(60);
    type Told = ScriptTold;
    type Error = Infallible;

    fn pass(
        &mut self,
        told: &mut ScriptTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        if told.told {
            return Ok(Vec::new());
        }
        told.told = true;
        Ok(self
            .tells
            .iter()
            .map(|(address, text)| Tell::notice(*address, *text, Wake::Now))
            .collect())
    }
}

/// The staff, where the chats of these members change their conversation.
pub(crate) struct Exchanging {
    pub(crate) staff: Arc<KeptStaff>,
    pub(crate) members: Vec<&'static str>,
}

impl Staff for Exchanging {
    fn reach(&self) -> Result<Reach, Refusal> {
        self.staff.reach()
    }

    fn exchanged(&self, _: &SettingsSet) -> Result<BTreeSet<String>, Refusal> {
        Ok(self.members.iter().map(ToString::to_string).collect())
    }

    fn key(&self, typed: NamedAction) -> Result<Option<Action>, Refusal> {
        self.staff.key(typed)
    }

    fn told(&self, action: &Action, set: &SettingsSet) -> Result<Told, Refusal> {
        self.staff.told(action, set)
    }
}

/// The staff, which reads no longer once the mailroom holds `most` messages.
struct Unread {
    staff: Arc<KeptStaff>,
    room: Arc<Room>,
    most: u64,
}

impl Staff for Unread {
    fn reach(&self) -> Result<Reach, Refusal> {
        match self.room.read(|mailroom| mailroom.seq()).0 < self.most {
            true => self.staff.reach(),
            false => Err(Refusal::new("the staff does not read")),
        }
    }

    fn exchanged(&self, set: &SettingsSet) -> Result<BTreeSet<String>, Refusal> {
        self.staff.exchanged(set)
    }

    fn key(&self, typed: NamedAction) -> Result<Option<Action>, Refusal> {
        self.staff.key(typed)
    }

    fn told(&self, action: &Action, set: &SettingsSet) -> Result<Told, Refusal> {
        self.staff.told(action, set)
    }
}

/// The staffed task's store, a mailroom, the state folder and the duties over them.
pub(crate) struct Desk {
    pub(crate) tasks: TaskFolder,
    pub(crate) store: Arc<Store>,
    pub(crate) staff: Arc<KeptStaff>,
    pub(crate) state: TempDir,
    pub(crate) room: Arc<Room>,
    clusters: Clusters,
    pub(crate) now: Hands,
    pub(crate) duties: Arc<Duties>,
    source: Arc<AlertSource>,
    /// The mailroom's seq once it started, before any message.
    started: u64,
}

impl Desk {
    pub(crate) fn new() -> Desk {
        Desk::with(ALERTS)
    }

    /// The daemon's own carry over `github`, which has read nothing yet.
    pub(crate) fn carry(&self, github: &Arc<FakeGitHub>) -> Arc<KeptCarry> {
        let known = Known::new(self.tasks.root().join("known"));
        Arc::new(KeptCarry::new(github.clone(), known, Carry::monotonic()))
    }

    /// The desk whose alert source is `alerts`.
    fn with(alerts: &str) -> Desk {
        let tasks = TaskFolder::open();
        tasks.staffed();
        Desk::over(tasks, alerts)
    }

    /// Another desk over the same store, as a daemon that starts anew: it has read nothing yet.
    pub(crate) fn anew(self) -> Desk {
        let now = self.now.now();
        let desk = Desk::over(self.tasks, ALERTS);
        desk.now.set(now);
        desk
    }

    /// The desk over the store in `tasks`.
    pub(crate) fn of(tasks: TaskFolder) -> Desk {
        Desk::over(tasks, ALERTS)
    }

    /// The same whose alert source is `alerts`.
    fn over(tasks: TaskFolder, alerts: &str) -> Desk {
        let store = Arc::new(Store::folder(tasks.root().to_owned()));
        let state = tempfile::tempdir().unwrap();
        let now = Hands::at(MORNING.parse().unwrap());
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started: At = now.now().into();
        let room = Arc::new(Room::of(
            Mailroom::start(&state.path().join("messages"), &history, started).unwrap(),
        ));
        let staff = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
        let duties = Arc::new(Duties {
            store: Arc::clone(store.reading()),
            sends: WatcherSends {
                room: Arc::clone(&room),
                staff: Arc::clone(&staff) as Arc<_>,
                clock: Arc::new(now.clone()),
                settings: settings(StaffLimits::default()),
            },
            records: Records {
                folder: state.path().join("watch-told"),
            },
            clock: Arc::new(now.clone()),
        });
        let clusters = Clusters::default();
        let started = room.read(|mailroom| mailroom.seq()).0;
        Desk {
            tasks,
            store,
            staff,
            state,
            room,
            clusters,
            now,
            duties,
            source: Arc::new(source(alerts).unwrap()),
            started,
        }
    }

    fn alerts(&self) -> SiteAlerts<Clusters> {
        SiteAlerts {
            source: Arc::clone(&self.source),
            kube: self.clusters.clone(),
            tried: Vec::new(),
        }
    }

    fn daily(&self) -> DailyLine<Clusters> {
        DailyLine {
            source: Arc::clone(&self.source),
            kube: self.clusters.clone(),
        }
    }

    /// One turn of the site alerts duty.
    fn alerts_turn(&self) -> Passed {
        self.duties.turn(&mut self.alerts())
    }

    /// One turn of the daily line duty.
    fn daily_turn(&self) -> Passed {
        self.duties.turn(&mut self.daily())
    }

    /// The texts of the messages a turn sent.
    fn texts(&self, passed: Passed) -> Vec<String> {
        match passed {
            Passed::Told(ids) => ids
                .into_iter()
                .map(|id| self.room.logged(id).text)
                .collect(),
            other => panic!("the turn did not run: {other:?}"),
        }
    }

    /// How many messages the mailroom logged since it started.
    pub(crate) fn messages(&self) -> u64 {
        self.room.read(|mailroom| mailroom.seq()).0 - self.started
    }

    /// The peer's ask `id` of the developer, who parked it until `need`.
    pub(crate) fn parks(&self, id: &str, need: &str) -> MessageId {
        let (id, at): (MessageId, At) = (id.parse().unwrap(), self.now.now().into());
        let ask = WatcherNotice {
            address: DEVELOPER.to_owned(),
            to: vec![DEVELOPER.to_owned()],
            text: "Which menu?".to_owned(),
            at,
            wake: Wake::Now,
        };
        let sent = Sent {
            sender: PEER.to_owned(),
            name: "dry-peer".to_owned(),
            notice: false,
            ..ask.sent(id)
        };
        let parked = Parked {
            id,
            by: DEVELOPER.to_owned(),
            at,
            until: need.parse().unwrap(),
            reason: "The menu says it.".to_owned(),
        };
        self.room
            .add(vec![Record::Sent(sent), parked.into()])
            .unwrap();
        id
    }

    /// The asks that wait in the developer's queue now.
    pub(crate) fn queue(&self) -> Vec<MessageId> {
        self.room.read(|mailroom| {
            mailroom
                .inbox(DEVELOPER)
                .queue()
                .map(|ask| ask.id)
                .collect()
        })
    }

    /// The id of the message logged next.
    fn next_id(&self) -> MessageId {
        self.room.read(|mailroom| mailroom.next_id())
    }

    pub(crate) fn at(&self, now: &str) {
        self.now.set(now.parse().unwrap());
    }

    /// Which members have what, and which of it their chats run, each action by its key.
    pub(crate) fn works(&self, has: &[(&str, &str)], runs: &[(&str, &str)]) {
        let action = |key: &str| key.parse::<Action>().unwrap();
        let mut runners = Runners::default();
        for (key, member) in has {
            runners.has(action(key), *member);
        }
        for (key, member) in runs {
            runners.runs(action(key), *member);
        }
        self.knows(runners);
    }

    /// The duties, where the chats of `members` change their conversation.
    pub(crate) fn exchanging(&self, members: &[&'static str]) -> Duties {
        self.over_staff(Arc::new(Exchanging {
            staff: Arc::clone(&self.staff),
            members: members.to_vec(),
        }))
    }

    /// The duties, of which `messages` go out from now on, and no other: the staff does not read then.
    pub(crate) fn failing_after(&self, messages: u64) -> Duties {
        self.over_staff(Arc::new(Unread {
            staff: Arc::clone(&self.staff),
            room: Arc::clone(&self.room),
            most: self.started + self.messages() + messages,
        }))
    }

    /// The duties over `staff`.
    fn over_staff(&self, staff: Arc<dyn Staff>) -> Duties {
        let Duties {
            store,
            sends,
            records,
            clock,
        } = &*self.duties;
        Duties {
            store: Arc::clone(store),
            sends: WatcherSends {
                staff,
                ..sends.clone()
            },
            records: records.clone(),
            clock: Arc::clone(clock),
        }
    }

    /// The mailroom knows who runs what, as `runners` tells.
    pub(crate) fn knows(&self, runners: Runners) {
        let end = LogEnd {
            file: self.tasks.root().join("staff/events.jsonl"),
            end: 0,
        };
        self.room.run(runners, Some(end));
    }

    /// A change, such as the owner's hold or its lift, appended to the roster.
    pub(crate) fn roster(&self, change: Change, kind: &str) {
        let line = change.line().unwrap();
        self.store
            .write(|write| write.add_lines(FOLDER, slice::from_ref(&line), kind))
            .unwrap();
    }

    /// What the duties can't do, each by its duty and its key.
    fn failing(&self) -> Vec<(String, String)> {
        let fails = self.duties.records.fails().expect("the records");
        fails.into_iter().map(|one| (one.duty, one.key)).collect()
    }

    fn record<T: for<'de> Deserialize<'de>>(&self, name: &str) -> Option<Saved<T>> {
        fs::read(self.record_file(name))
            .ok()
            .map(|bytes| serde_json::from_slice(&bytes).unwrap())
    }

    /// Writes duty `name`'s record as `json`, as a daemon saved it before this one started.
    pub(crate) fn saved(&self, name: &str, json: &str) {
        let file = self.record_file(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, json).unwrap();
    }

    fn record_file(&self, name: &str) -> PathBuf {
        self.state
            .path()
            .join("watch-told")
            .join(format!("{name}.json"))
    }
}

/// `test_an_alert_that_starts_firing_tells_the_team_lead_once`: a notice from the watcher to the address `team-lead`,
/// which reaches the task's team lead, and no news while the alert still fires.
/// Break: the pass keeps the record it read, and every turn tells the alert again.
#[test]
fn an_alert_that_starts_firing_tells_the_team_lead_once() {
    let desk = Desk::new();
    assert_eq!(desk.alerts_turn(), Passed::Told(Vec::new()));
    desk.clusters
        .fire("acme-production", vec![RawAlert::of("a1")]);
    let Passed::Told(ids) = desk.alerts_turn() else {
        panic!("the turn did not run")
    };
    let sent: Vec<Sent> = ids.into_iter().map(|id| desk.room.logged(id)).collect();
    let shape: Vec<_> = sent
        .iter()
        .map(|m| {
            (
                m.sender.as_str(),
                m.address.as_str(),
                m.notice,
                m.to.clone(),
                m.text.clone(),
            )
        })
        .collect();
    assert_eq!(
        shape,
        vec![(WATCHER, "team-lead", true, vec![LEAD.to_owned()], fires())]
    );
    let alerts = Teller {
        duty: "alerts".to_owned(),
        of: None,
    };
    assert_eq!(sent[0].teller, Some(alerts), "it names its duty");
    assert_eq!(
        desk.alerts_turn(),
        Passed::Told(Vec::new()),
        "an alert still firing is no news"
    );
}

/// `test_the_daily_line_goes_to_the_managers_once_a_day_from_its_time`: a notice to `manager`, which reaches every
/// manager, once a day from 07:00 UTC.
/// Break: the pass records no date, and every turn after 07:00 sends the line again.
#[test]
fn the_daily_line_goes_to_the_managers_once_a_day_from_its_time() {
    let desk = Desk::new();
    desk.at("2026-12-06T06:59:00Z");
    assert_eq!(desk.daily_turn(), Passed::Told(Vec::new()));
    desk.at(MORNING);
    let Passed::Told(ids) = desk.daily_turn() else {
        panic!("the turn did not run")
    };
    let sent: Vec<Sent> = ids.into_iter().map(|id| desk.room.logged(id)).collect();
    let shape: Vec<_> = sent
        .iter()
        .map(|m| (m.address.as_str(), m.notice, m.to.clone()))
        .collect();
    assert_eq!(shape, vec![("manager", true, vec![MANAGER.to_owned()])]);
    assert!(
        sent[0].text.starts_with(&format!(
            "{DAILY_ALERT}, 2026-12-06 07:05 UTC:\n- staging: "
        )),
        "{}",
        sent[0].text
    );
    assert_eq!(
        desk.daily_turn(),
        Passed::Told(Vec::new()),
        "one line a day"
    );
    desk.at("2026-12-07T07:00:00Z");
    assert_eq!(desk.texts(desk.daily_turn()).len(), 1);
}

/// The daily line's next turn is at the next `daily` UTC: today's while it is ahead, tomorrow's once it passed. A
/// failed turn is tried again within [`RETRY`].
/// Break: wait five minutes after each turn, and the duty wakes 288 times a day to send one line.
/// Break: wait until the next `daily` after a failed turn too, and a line whose post failed goes out a day late.
#[test]
fn the_daily_line_waits_until_its_next_time() {
    let desk = Desk::new();
    let daily = desk.daily();
    let wait = |now: &str| daily.every(now.parse().unwrap());
    assert_eq!(wait("2026-12-06T06:59:00Z"), Duration::from_secs(60));
    assert_eq!(wait("2026-12-06T07:00:00Z"), Duration::from_secs(24 * 3600));
    assert_eq!(wait(MORNING), Duration::from_secs(24 * 3600 - 300));
    assert_eq!(Passed::Told(Vec::new()).wait(wait(MORNING)), wait(MORNING));
    assert_eq!(Passed::Failed.wait(wait(MORNING)), RETRY);
    assert_eq!(
        Passed::Failed.wait(Duration::from_secs(60)),
        Duration::from_secs(60)
    );
}

/// A turn whose second message does not go out keeps its first as posted: the next turn sends the second alone, and
/// the one after tells nothing.
/// Break: save nothing between the posts, and the next turn sends the first again.
#[test]
fn a_turn_whose_second_post_fails_sends_the_first_once() {
    let desk = Desk::new();
    let mut script = Script {
        tells: vec![("manager", "first"), ("manager", "second")],
    };
    assert_eq!(desk.failing_after(1).turn(&mut script), Passed::Failed);
    assert_eq!(desk.texts(desk.duties.turn(&mut script)), vec!["second"]);
    assert_eq!(desk.messages(), 2, "the first went out once");
    assert_eq!(desk.duties.turn(&mut script), Passed::Told(Vec::new()));
    let record = desk.record::<ScriptTold>("script").expect("the record");
    assert_eq!(
        (record.told, record.posted),
        (ScriptTold { told: true }, Vec::new())
    );
}

/// A duty that says what [`Script`] does, and keeps which of it reached its address.
struct Keeps {
    script: Script,
    reached: Vec<String>,
}

impl Duty for Keeps {
    const NAME: &'static str = "keeps";
    const EVERY: Duration = Script::EVERY;
    type Told = ScriptTold;
    type Error = Infallible;

    fn pass(
        &mut self,
        told: &mut ScriptTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        self.script.pass(told, now)
    }

    fn posted(&mut self, tells: &[&Tell]) {
        self.reached
            .extend(tells.iter().map(|tell| tell.text.clone()));
    }
}

/// Breaks: tell a duty of a message that did not go out, or that a team lead heard in its reader's place; or forget the one that
/// went out in a turn that was cut, which is not sent again.
#[test]
fn a_duty_hears_which_of_its_messages_reached_their_address() {
    let desk = Desk::new();
    let mut duty = Keeps {
        script: Script {
            tells: vec![
                ("manager", "first"),
                ("no-such-role", "second"),
                ("manager", "third"),
            ],
        },
        reached: Vec::new(),
    };
    assert_eq!(desk.failing_after(1).turn(&mut duty), Passed::Failed);
    assert_eq!(duty.reached, [""; 0]);
    desk.duties.turn(&mut duty);
    assert_eq!(duty.reached, ["first", "third"]);
    assert_eq!(desk.messages(), 3, "the first went out once");
}

/// Three messages, the middle one to an address that nobody has: each goes out once, that one to a team lead. Breaks: end the
/// turn at it, and the last is never told; or save nothing, and the first is told at each turn.
#[test]
fn an_address_that_nobody_has_holds_up_no_other_message() {
    let desk = Desk::new();
    let mut script = Script {
        tells: vec![
            ("manager", "first"),
            ("no-such-role", "second"),
            ("manager", "third"),
        ],
    };
    let told = desk.texts(desk.duties.turn(&mut script));
    let [first, second, third] = told.as_slice() else {
        panic!("three messages, not {told:#?}");
    };
    assert_eq!((&**first, &**third), ("first", "third"));
    assert!(
        second.starts_with("**no-such-role can't be reached")
            && second.ends_with("second"),
        "{second}"
    );
    assert_eq!(desk.duties.turn(&mut script), Passed::Told(Vec::new()));
}

/// A company that has hired nobody yet: a duty's word waits without a warning, however long, and goes out at the first
/// turn after somebody is hired. Breaks: fail the turn; take the word for told.
#[test]
fn a_duty_s_word_waits_until_somebody_is_hired() {
    let desk = Desk::over(TaskFolder::open(), ALERTS);
    let mut script = Script {
        tells: vec![("manager", "first")],
    };
    let mut turn = || Warnings::during(|| desk.duties.turn(&mut script));
    for now in [MORNING, "2026-12-06T09:05:00Z"] {
        desk.at(now);
        let (passed, log) = turn();
        assert_eq!(passed, Passed::Unheard, "{log}");
        assert_eq!(log, "", "nobody can mend it");
    }
    assert_eq!(desk.messages(), 0);
    desk.tasks.staffed();
    let (passed, log) = turn();
    assert_eq!(desk.texts(passed), vec!["first"], "{log}");
}

/// Two turns that fail between their posts keep every message either posted, in whatever order the next names them:
/// the third turn sends only the one that never went out.
/// Break: save only the failing turn's own posts, and the third turn sends `first` again.
#[test]
fn turns_that_fail_twice_keep_every_post() {
    let desk = Desk::new();
    let mut script = Script {
        tells: vec![("manager", "first"), ("manager", "last")],
    };
    assert_eq!(desk.failing_after(1).turn(&mut script), Passed::Failed);
    script.tells.insert(0, ("manager", "news"));
    assert_eq!(desk.failing_after(1).turn(&mut script), Passed::Failed);
    let posted = desk
        .record::<ScriptTold>("script")
        .expect("the record")
        .posted;
    assert_eq!(
        posted,
        [Out::of("manager", "news"), Out::of("manager", "first")]
    );
    assert_eq!(desk.texts(desk.duties.turn(&mut script)), vec!["last"]);
    assert_eq!(desk.messages(), 3, "first, news and last, each once");
}

/// A cluster that doesn't answer is told to the alerts' address after an hour, while the other's alerts go on; and once
/// when it answers. Break: keep no word of what a pass tried, and nobody hears.
#[test]
fn a_cluster_that_does_not_read_for_an_hour_is_told_once_and_once_when_it_reads() {
    let desk = Desk::new();
    desk.clusters
        .down
        .lock()
        .unwrap()
        .push("acme-production".into());
    desk.alerts_turn();
    desk.at("2026-12-06T08:04:00Z");
    desk.alerts_turn();
    assert_eq!(desk.messages(), 0);
    desk.at("2026-12-06T08:05:00Z");
    let id = desk.next_id();
    desk.alerts_turn();
    desk.alerts_turn();
    assert_eq!(desk.messages(), 1);
    let failing = desk.room.logged(id).text;
    assert!(
        failing.contains("- the alerts of production, since 2026-12-06 07:05 UTC.")
            && !failing.contains("staging"),
        "{failing}"
    );
    assert_eq!(
        desk.failing(),
        [("alerts".into(), "alerts production".into())]
    );
    desk.clusters.down.lock().unwrap().clear();
    let id = desk.next_id();
    desk.alerts_turn();
    assert_eq!(desk.messages(), 2);
    let works = desk.room.logged(id).text;
    assert!(
        works.starts_with("**Works again:**\n- the alerts of production,"),
        "{works}"
    );
}

/// A duty whose every turn fails, a panic too, is told to a team lead after an hour. Break: say nothing of a failed
/// turn but in the log.
#[test]
fn a_duty_that_fails_for_an_hour_is_told_to_a_team_lead_once() {
    let desk = Desk::new();
    *desk.clusters.broken.lock().unwrap() = true;
    assert_eq!(desk.alerts_turn(), Passed::Failed);
    desk.at("2026-12-06T08:05:00Z");
    let id = desk.next_id();
    assert_eq!(desk.alerts_turn(), Passed::Failed);
    assert_eq!(desk.alerts_turn(), Passed::Failed);
    assert_eq!(desk.messages(), 1);
    let told = desk.room.logged(id);
    assert_eq!(told.to, [LEAD]);
    assert!(
        told.text
            .contains("- the daemon's duty `alerts`, since 2026-12-06 07:05 UTC."),
        "{}",
        told.text
    );
    assert_eq!(desk.failing(), [("alerts".into(), "turn".into())]);
    *desk.clusters.broken.lock().unwrap() = false;
    assert_eq!(desk.alerts_turn(), Passed::Told(Vec::new()));
    assert_eq!(desk.messages(), 2, "it works again");
}

/// A duty that tries things and can do none of them.
struct Trying(Vec<Tried>);

impl Duty for Trying {
    const NAME: &'static str = "trying";
    const EVERY: Duration = RETRY;
    type Told = ();
    type Error = Infallible;

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Infallible> {
        Ok(Vec::new())
    }

    fn tried(&self) -> &[Tried] {
        &self.0
    }
}

/// What an address that can't be reached would hear goes to a team lead, and holds up no other. Breaks, each in turn:
/// save the record after the last message alone; end at the first that doesn't go out; only log it.
#[test]
fn an_address_that_cannot_be_reached_makes_no_other_hear_twice() {
    let desk = Desk::new();
    let failing = |what: &str, to: &str| Tried {
        key: TryKey::of("thing", what),
        what: what.to_owned(),
        to: to.to_owned(),
        patience: PATIENCE,
        failed: Some("no answer".to_owned()),
    };
    let mut trying = Trying(vec![
        failing("one", "manager"),
        failing("two", "no-such-role"),
        failing("three", "team-lead"),
    ]);
    desk.duties.turn(&mut trying);
    desk.at("2026-12-06T08:05:00Z");
    let first = desk.next_id();
    desk.duties.turn(&mut trying);
    assert_eq!(desk.messages(), 3, "one for each address");
    assert!(desk.room.logged(first).text.contains("- one,"));
    desk.duties.turn(&mut trying);
    assert_eq!(desk.messages(), 3, "each once");
}

/// Under the owner's hold no turn runs; the first turn after the lift tells what came meanwhile.
/// Break: no look at the roster, and the alert is told under the hold.
#[test]
fn under_the_owner_s_hold_no_turn_runs_and_the_first_after_the_lift_tells() {
    let desk = Desk::new();
    let at: At = MORNING.parse::<Timestamp>().unwrap().into();
    desk.roster(
        Change::Held {
            at,
            entry: "u-1".into(),
            words: "stop all".into(),
            except: Default::default(),
        },
        "staff hold",
    );
    desk.clusters
        .fire("acme-production", vec![RawAlert::of("a1")]);
    assert_eq!(desk.alerts_turn(), Passed::Held);
    assert_eq!(desk.messages(), 0);
    desk.roster(
        Change::Lifted {
            at,
            entry: "u-2".into(),
            words: "go on".into(),
            stops: None,
        },
        "staff lift",
    );
    assert_eq!(desk.texts(desk.alerts_turn()), vec![fires()]);
}

/// A message that does not go out leaves the record as it was, so the next turn tells the news again.
/// Break: save the record before the posts, and the second alert is never told.
#[test]
fn a_message_that_does_not_go_out_leaves_the_record_so_the_next_turn_tells_again() {
    let desk = Desk::new();
    let alerts = ["a1", "a2"].map(RawAlert::of).to_vec();
    desk.clusters.fire("acme-production", alerts);
    let failing = desk.failing_after(1);
    assert_eq!(failing.turn(&mut desk.alerts()), Passed::Failed);
    let record = desk.record::<AlertsTold>("alerts").expect("what went out");
    assert_eq!(record.told, AlertsTold::default());

    assert_eq!(desk.texts(desk.alerts_turn()), vec![fires()]);
    assert_eq!(desk.messages(), 2, "each alert once");
}

/// Break: keep the checks' record under the name an older co reads as times alone, and none of its checks runs after a way
/// back.
#[test]
fn the_checks_leave_the_record_of_an_older_version_as_it_was() {
    let desk = Desk::new();
    let older = r#"{"told":{"disk":"2026-12-06T07:00:00Z"},"posted":[]}"#;
    desk.saved("checks", older);
    let checkout = Checkout::new();
    checkout.program("disk", "true");
    checkout.program("queue", "true");
    desk.duties.turn(&mut checkout.duty());
    assert_eq!(
        fs::read_to_string(desk.record_file("checks")).unwrap(),
        older
    );
    let own = desk
        .record::<ChecksTold>("company-checks")
        .expect("its own record");
    assert_ne!(own.told, ChecksTold::default());
}

/// Break: read the record of a duty by the type it has now, and one that kept nothing in the version before never runs again.
#[test]
fn a_duty_that_kept_nothing_before_begins_with_an_empty_memory() {
    let desk = Desk::new();
    desk.saved("alerts", r#"{"told":null,"posted":[]}"#);
    assert_eq!(desk.alerts_turn(), Passed::Told(Vec::new()));
}

/// A turn that panics is a failed turn: the record stands, and the next turn runs.
/// Break: no catch around the turn, and the panic ends the duty's thread.
#[test]
fn a_turn_that_panics_fails_and_the_record_stands() {
    let desk = Desk::new();
    desk.clusters
        .fire("acme-production", vec![RawAlert::of("a1")]);
    *desk.clusters.broken.lock().unwrap() = true;
    assert_eq!(desk.alerts_turn(), Passed::Failed);
    assert!(desk.record::<AlertsTold>("alerts").is_none());
    *desk.clusters.broken.lock().unwrap() = false;
    assert_eq!(desk.texts(desk.alerts_turn()), vec![fires()]);
}

/// A duty's thread takes its first turn at once and ends at its next wait once stopped.
#[test]
fn a_duty_s_thread_takes_its_first_turn_at_once_and_ends_when_stopped() {
    let desk = Desk::new();
    desk.clusters
        .fire("acme-production", vec![RawAlert::of("a1")]);
    let mut running = Running::default();
    running.start(&desk.duties, desk.alerts()).unwrap();
    let first = desk.room.wait(Instant::now() + BOUND, |mailroom| {
        (mailroom.seq().0 > desk.started).then_some(())
    });
    assert_eq!(first, Some(()), "no turn within {BOUND:?}");
    running.stop();
    assert_eq!(desk.messages(), 1);
}

/// News of the test's own.
struct Posts {
    posts: Receiver<()>,
    /// Dropped with it, once nobody hears it any more.
    _heard: Option<Sender<()>>,
}

impl News for Posts {
    fn wait(&mut self) -> io::Result<()> {
        self.posts.recv().map_err(io::Error::other)
    }
}

/// A duty that says each pass, and whose pace alone brings no second one.
struct Heard {
    news: Mutex<Option<Posts>>,
    passes: Sender<()>,
}

impl Duty for Heard {
    const NAME: &'static str = "heard";
    const EVERY: Duration = BOUND.saturating_mul(100);
    type Told = ();
    type Error = mpsc::SendError<()>;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let news = self.news.lock().expect("the news").take();
        Ok(news.map(|posts| Box::new(posts) as Box<dyn News>))
    }

    fn pass(&mut self, _: &mut (), _: Timestamp) -> Result<Vec<Tell>, Self::Error> {
        self.passes.send(())?;
        Ok(Vec::new())
    }
}

/// Break: start no thread for a duty's news, and no second pass comes.
#[test]
fn a_duty_s_news_brings_its_next_pass_at_once() {
    let desk = Desk::new();
    let (post, posts) = mpsc::channel();
    let (passes, passed) = mpsc::channel();
    let news = Mutex::new(Some(Posts {
        posts,
        _heard: None,
    }));
    let mut running = Running::default();
    running.start(&desk.duties, Heard { news, passes }).unwrap();
    assert_eq!(passed.recv_timeout(BOUND), Ok(()));
    post.send(()).unwrap();
    assert_eq!(passed.recv_timeout(BOUND), Ok(()));
    running.stop();
}

/// A duty that says at each pass the setting it was made of and what its file holds; a change of the file or its pace alone
/// brings another.
struct Set {
    to: u8,
    file: PathBuf,
    passes: Sender<(u8, String)>,
}

impl Duty for Set {
    const NAME: &'static str = "set";
    const EVERY: Duration = Heard::EVERY;
    type Told = ();
    type Error = mpsc::SendError<(u8, String)>;

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.file.clone()]
    }

    fn pass(&mut self, _: &mut (), _: Timestamp) -> Result<Vec<Tell>, Self::Error> {
        let held = fs::read_to_string(&self.file).expect("the file it follows");
        self.passes.send((self.to, held))?;
        Ok(Vec::new())
    }
}

/// Breaks: keep the duty of the start; start none for a setting that names nothing yet; let it go on once the setting is
/// gone; or follow no file of the one that is made anew.
#[test]
fn a_duty_is_made_anew_when_its_setting_changes() {
    let desk = Desk::new();
    let folder = TempDir::new().unwrap();
    let file = folder.path().join("followed");
    fs::write(&file, "").unwrap();
    let (passes, passed) = mpsc::channel();
    let setting = Live::from(None);
    let mut running = Running::default();
    let of = file.clone();
    running
        .start_live(&desk.duties, &setting, move |to: &Option<u8>| {
            Some(Set {
                to: (*to)?,
                file: of.clone(),
                passes: passes.clone(),
            })
        })
        .unwrap();

    // A thread that saw a change before its bell passes once more by the same setting.
    let passes_until = |to: u8, held: &str| -> Vec<u8> {
        iter::repeat_with(|| passed.recv_timeout(BOUND))
            .map(|pass| {
                pass.unwrap_or_else(|e| panic!("no pass by {to} with {held:?}: {e}"))
            })
            .take_while(|(by, holds)| (*by, holds.as_str()) != (to, held))
            .map(|(by, _)| by)
            .collect()
    };
    for to in [1, 2] {
        assert!(setting.take(Some(to)));
        let before = passes_until(to, "");
        assert!(before.iter().all(|by| *by + 1 == to), "{before:?}");
    }
    assert!(!setting.take(Some(2)), "the same");
    fs::write(&file, "more").unwrap();
    let before = passes_until(2, "more");
    assert!(before.iter().all(|by| *by == 2), "{before:?}");

    // The third one's first pass shows that the thread took the change to none before it.
    assert!(setting.take(None));
    fs::write(&file, "again").unwrap();
    assert!(setting.take(Some(3)));
    let before = passes_until(3, "again");
    assert!(before.iter().all(|by| *by == 2), "{before:?}");
    running.stop();
}

/// [`Heard`], which rests after each pass.
struct Rests(Heard);

impl Duty for Rests {
    const REST: Duration = Duration::from_millis(300);
    const NAME: &'static str = "rests";
    const EVERY: Duration = Heard::EVERY;
    type Told = ();
    type Error = mpsc::SendError<()>;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        self.0.news()
    }

    fn pass(&mut self, told: &mut (), now: Timestamp) -> Result<Vec<Tell>, Self::Error> {
        self.0.pass(told, now)
    }
}

/// Breaks: start a pass at each piece of news, and the second comes before the rest is over; keep the news of the rest for
/// later passes, and more than two run.
#[test]
fn news_that_comes_while_a_duty_rests_brings_one_pass_after_the_rest() {
    let desk = Desk::new();
    let (post, posts) = mpsc::channel();
    let (passes, passed) = mpsc::channel();
    let news = Mutex::new(Some(Posts {
        posts,
        _heard: None,
    }));
    let mut running = Running::default();
    let started = Instant::now();
    running
        .start(&desk.duties, Rests(Heard { news, passes }))
        .unwrap();
    assert_eq!(passed.recv_timeout(BOUND), Ok(()));
    for _ in 0..5 {
        post.send(()).unwrap();
    }
    assert_eq!(passed.recv_timeout(BOUND), Ok(()));
    assert!(started.elapsed() >= Rests::REST, "{:?}", started.elapsed());
    running.stop();
    assert_eq!(passed.try_iter().count(), 0, "one pass answered all five");
}

/// A duty whose every way to hear of a change fails, and its passes with them.
struct Deaf;

impl Duty for Deaf {
    const NAME: &'static str = "deaf";
    const EVERY: Duration = BOUND.saturating_mul(100);
    type Told = ();
    type Error = io::Error;

    fn follows(&self) -> Vec<PathBuf> {
        vec![PathBuf::from("/no/such/folder/file")]
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Err(io::Error::other("no news"))
    }

    fn pass(&mut self, _: &mut (), _: Timestamp) -> Result<Vec<Tell>, Self::Error> {
        Err(io::Error::other("no pass"))
    }
}

/// A reader of the log knows a warning by its words, so a second duty that fails is a new one there.
/// Break: name the duty in a field alone.
#[test]
fn a_warning_of_a_duty_that_fails_names_it_in_its_words() {
    let desk = Desk::new();
    let (passed, turn) = Warnings::during(|| desk.duties.turn(&mut Deaf));
    assert!(matches!(passed, Passed::Failed));
    let mut running = Running::default();
    let (started, start) = Warnings::during(|| running.start(&desk.duties, Deaf));
    started.unwrap();
    running.stop();
    for (log, words) in [
        (
            &turn,
            "duties: the turn of deaf failed; what it told stands",
        ),
        (&start, "duties: no change there brings deaf a pass"),
        (&start, "duties: no news there brings deaf a pass"),
    ] {
        assert!(log.contains(words), "{words}: {log}");
    }
}

/// Set in the child that the next test runs itself in: the lines come from threads of the duty's own.
const CHILD: &str = "CO_TEST_NEWS_CHILD";
const TEST: &str = "duties::news_that_ends_is_a_warning_only_while_its_duty_runs";

/// The daemon stops its duties and starts them anew at each change of its settings, and what told them of news goes with
/// them. Breaks: warn of news that ended with its duty; say nothing of news that ended before it.
#[test]
fn news_that_ends_is_a_warning_only_while_its_duty_runs() {
    if env::var_os(CHILD).is_none() {
        let ran = process::Command::new(env::current_exe().expect("this program"))
            .args(["--exact", TEST])
            .env(CHILD, "1")
            .output()
            .expect("the test in its own process");
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let log = Warnings::everywhere();
    let heard_no_more = || {
        log.text()
            .matches("the news of heard is heard no more")
            .count()
    };
    for (stops, warnings) in [(true, 0), (false, 1)] {
        let desk = Desk::new();
        let (post, posts) = mpsc::channel();
        let (passes, passed) = mpsc::channel();
        let (hearing, ended) = mpsc::channel();
        let news = Mutex::new(Some(Posts {
            posts,
            _heard: Some(hearing),
        }));
        let mut running = Running::default();
        running.start(&desk.duties, Heard { news, passes }).unwrap();
        assert_eq!(passed.recv_timeout(BOUND), Ok(()));

        if stops {
            running.stop();
            drop(post);
            assert_eq!(
                ended.recv_timeout(BOUND),
                Err(RecvTimeoutError::Disconnected)
            );
        } else {
            drop(post);
            assert_eq!(
                ended.recv_timeout(BOUND),
                Err(RecvTimeoutError::Disconnected)
            );
            running.stop();
        }

        assert_eq!(heard_no_more(), warnings, "{}", log.text());
    }
}

/// One kubectl run, as the runner saw it: its argv and its deadline.
#[derive(Debug, Clone, PartialEq)]
struct Read {
    argv: Vec<String>,
    deadline: Duration,
}

impl Read {
    /// A read of `path` through `context`, ended past 30 s.
    fn of(context: &str, path: &str) -> Read {
        Read {
            argv: ["kubectl", "--context", context, "get", "--raw", path]
                .map(str::to_owned)
                .to_vec(),
            deadline: Duration::from_secs(30),
        }
    }
}

/// kubectl, as the runner sees each read, and what it answers.
#[derive(Clone, Default)]
struct Ran {
    reads: Arc<Mutex<Vec<Read>>>,
    answer: Arc<Mutex<Option<Done>>>,
}

impl Ran {
    /// The next reads exit `code`, writing `stdout` and `stderr`.
    fn answer(&self, code: i32, stdout: &str, stderr: &str) {
        *self.answer.lock().unwrap() = Some(Done {
            program: "kubectl".into(),
            code: Some(code),
            signal: None,
            stdout: stdout.into(),
            stderr: stderr.into(),
        });
    }
}

impl CommandRunner for Ran {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        self.reads.lock().unwrap().push(Read {
            argv: command.argv().to_vec(),
            deadline: command.deadline(),
        });
        Ok(self.answer.lock().unwrap().clone().expect("an answer"))
    }
}

/// Python's `kube_get`: `kubectl --context <context> get --raw <path>`, ended past 30 s; a failure names the context
/// and the first 300 characters of kubectl's standard error, stripped.
/// Break: name the whole standard error, and a long one fills the daily line.
/// Break: a deadline past 30 s, and one stuck read holds up the duty's thread.
#[test]
fn kubectl_reads_through_the_context_and_names_a_failure_by_its_stderr() {
    let ran = Ran::default();
    let kubectl = Kubectl {
        runner: Arc::new(ran.clone()),
    };
    ran.answer(0, "[]", "");
    assert_eq!(kubectl.get("acme-staging", "/api/v1/x?y=1").unwrap(), "[]");
    ran.answer(1, "", &format!("  {}\n", "e".repeat(400)));
    let failed = kubectl.get("acme-production", "/p").unwrap_err();
    assert_eq!(
        failed.to_string(),
        format!(
            "acme-production: `kubectl get --raw` failed: {}",
            "e".repeat(300)
        )
    );
    assert_eq!(
        *ran.reads.lock().unwrap(),
        vec![
            Read::of("acme-staging", "/api/v1/x?y=1"),
            Read::of("acme-production", "/p")
        ]
    );
}

/// The run watch through the shell: its first turn starts from the record a daemon saved before it, in the shape that
/// daemon wrote with `imported_at`, so a failed run told then is not told again; a run refused for billing is a notice
/// to the row's address and a message to the managers that waits on an answer.
/// Break: name the run watch's record otherwise than `runs`, and a restart tells run 27 again.
/// Break: refuse a record field the daemon does not know, and every turn after the upgrade fails.
#[test]
fn the_run_watch_starts_from_its_record_and_asks_the_managers_about_a_billing_block() {
    let desk = Desk::new();
    desk.saved(
        "runs",
        &format!(
            r#"{{"imported_at": "2026-12-06T07:00:00+00:00", "told": {{"runs": {{"{REPO}": {{"live.yml:schedule": [27]}}}}, "asked": {{"{REPO}": ""}}, "alerts": {{}}}}}}"#
        ),
    );
    let mut actions = Actions::default();
    actions.live(27, "failure", "live.yml", false);
    actions.live(28, "failure", "live.yml", true);
    let mut runs = Runs::new(
        Live::from(WatchedRows {
            runs: vec![row(REPO, &["live.yml"], "schedule", "team-lead")],
            ..WatchedRows::default()
        }),
        actions,
    );

    let Passed::Told(ids) = desk.duties.turn(&mut runs) else {
        panic!("the turn did not run")
    };
    let sent: Vec<Sent> = ids.into_iter().map(|id| desk.room.logged(id)).collect();
    let shape: Vec<_> = sent
        .iter()
        .map(|m| {
            (
                m.sender.as_str(),
                m.address.as_str(),
                m.notice,
                m.to.clone(),
            )
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            (WATCHER, "team-lead", true, vec![LEAD.to_owned()]),
            (WATCHER, "manager", false, vec![MANAGER.to_owned()]),
        ]
    );
    assert!(
        sent.iter()
            .all(|m| m.text.contains(&format!("{REPO}/actions/runs/28")))
    );
    assert_eq!(
        desk.duties.turn(&mut runs),
        Passed::Told(Vec::new()),
        "each run told once"
    );
    let record = desk
        .record::<RunsTold>("runs")
        .expect("the run watch's record");
    assert_eq!(
        serde_json::to_string(&record.told.runs).expect("the record writes"),
        format!(r#"{{"{REPO}":{{"live.yml:schedule":[27,28]}}}}"#)
    );
}

/// A duty whose next look is at the moment it holds, and whose passes all fail.
struct Due(Option<Timestamp>, Sender<()>);

impl Duty for Due {
    const NAME: &'static str = "due";
    const EVERY: Duration = Duration::from_secs(60);
    const PAUSE: Duration = Duration::from_millis(50);
    type Told = ();
    type Error = io::Error;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.0
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, io::Error> {
        self.1.send(()).map_err(io::Error::other)?;
        Err(io::Error::other("the source does not read"))
    }
}

/// Breaks: wait past [`Duty::EVERY`]; or run again without a pause where the moment is past already.
#[test]
fn the_next_look_is_at_its_moment_within_the_pause_and_the_pace() {
    let now: Timestamp = MORNING.parse().unwrap();
    let (passed, _) = mpsc::channel();
    let wait = |next: Option<i64>| {
        Due(
            next.map(|seconds| now + SignedDuration::from_secs(seconds)),
            passed.clone(),
        )
        .every(now)
    };
    assert_eq!(wait(None), Duration::from_secs(60));
    assert_eq!(wait(Some(20)), Duration::from_secs(20));
    assert_eq!(wait(Some(3_600)), Duration::from_secs(60));
    assert_eq!(wait(Some(-3_600)), Duration::from_millis(50));
}

/// A duty whose moment passed while its source does not read runs again, though not before [`CALM`] is over.
/// Break: wait [`Duty::PAUSE`] alone after a failed turn, and it runs each second for as long as the fault lasts.
#[test]
fn a_duty_that_fails_past_its_moment_is_looked_at_again_in_a_minute() {
    let desk = Desk::new();
    let (passed, passes) = mpsc::channel();
    let mut due = Due(Some(Timestamp::UNIX_EPOCH), passed);
    for _ in 0..2 {
        let turn = desk.duties.turn(&mut due);
        assert_eq!(turn, Passed::Failed);
        assert_eq!(turn.wait(due.every(desk.duties.clock.now())), CALM);
    }
    assert_eq!(passes.try_iter().count(), 2);
}

/// Breaks: leave a word for whoever works on a row with the member that has it; or guess by its text that one for the member
/// is for whoever works on the row, and the member never hears it.
#[test]
fn a_duty_says_whether_its_word_is_for_the_piece_or_the_member() {
    let desk = Desk::new();
    let row = "developer/work/T-0001/Menu";
    desk.works(&[(row, "local_developer")], &[]);
    let menu: Subtask = "T-0001/Menu".parse().unwrap();
    let mut words = Words(vec![
        Tell::notice(
            To::piece("local_developer", [menu]),
            "T-0001 row `Menu`: its run failed.",
            Wake::Now,
        ),
        Tell::notice("local_developer", "T-0001/Menu is free again.", Wake::Now),
    ]);
    let Passed::Told(ids) = desk.duties.turn(&mut words) else {
        panic!("the turn did not run");
    };
    let to: Vec<String> = ids
        .into_iter()
        .flat_map(|id| desk.room.logged(id).to)
        .collect();
    assert_eq!(to, [row, "local_developer"]);
}

/// Breaks: leave the word that starts a chat with its member, whose next chat reads it at other work; lay it at an action that
/// the member's chat does not read, and nobody is started; or ring that chat under the member's own name.
#[test]
fn a_call_lies_at_its_action_once_the_members_chat_reads_it() {
    let desk = Desk::new();
    let [row, review, coming] = [
        "developer/work/T-0001/Menu",
        "developer/review/acme/shop#7",
        "developer/draft/T-0001/Menu/1",
    ];
    let action = |key: &str| key.parse::<Action>().unwrap();
    let mut runners = Runners::default();
    runners.runs(action(row), "local_developer");
    runners.comes(&action(coming), "local_developer");
    desk.knows(runners);
    for (key, to) in [(row, row), (coming, coming), (review, "local_developer")] {
        let address = To::called("local_developer", action(key));
        let word = Tell::act(address, format!("It goes on with {key}."), Wake::Now);
        let Passed::Told(ids) = desk.duties.turn(&mut Words(vec![word])) else {
            panic!("the turn did not run");
        };
        let sent = desk.room.logged(ids[0]);
        assert_eq!((sent.to, sent.address.as_str()), (vec![to.to_owned()], key));
    }
}

/// Breaks: leave the word about a review with the member whose chat has left it, which reads it at other work; or lay one at a
/// review that nobody reads any more, and no lead hears it.
#[test]
fn a_word_about_an_action_waits_there_while_somebody_will_read_it() {
    let desk = Desk::new();
    let [left, over] = [
        "developer/review/acme/shop#7",
        "developer/review/acme/shop#8",
    ];
    let action = |key: &str| key.parse::<Action>().unwrap();
    let mut runners = Runners::default();
    runners.opens(&action(left));
    desk.knows(runners);
    for (key, to) in [(left, left), (over, "local_team-lead")] {
        let address = To::action("local_developer", action(key));
        let word = Tell::notice(address, format!("The run of {key} ended."), Wake::Now);
        let Passed::Told(ids) = desk.duties.turn(&mut Words(vec![word])) else {
            panic!("the turn did not run");
        };
        assert_eq!(desk.room.logged(ids[0]).to, [to]);
    }
}

/// A duty that names these messages.
struct Words(Vec<Tell>);

impl Duty for Words {
    const NAME: &'static str = "words";
    const EVERY: Duration = Duration::from_secs(60);
    type Told = ();
    type Error = Infallible;

    fn pass(&mut self, _: &mut (), _: Timestamp) -> Result<Vec<Tell>, Infallible> {
        Ok(self.0.clone())
    }
}
