//! The check of what the daemon itself costs: when it is judged, by what, and what is told.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use co_core::{Build, Env, Home, System};
use co_fixtures::github::FakeGitHub;
use co_store::store::ReadStore;
use co_watch::checks::{Check, Checks, ChecksTold, Costs, OwnChecks, OwnCosts, TestsOf};
use co_watch::duty::{Duty as _, RETRY};
use jiff::Timestamp;

const HOUR: u64 = 3600;
const MIB: u64 = 1024 * 1024;

/// What a daemon costs, as the test sets it.
struct Spent {
    started: Timestamp,
    /// The processor time.
    used: Duration,
    /// How much of a core it uses while the check waits.
    core: f64,
    /// The memory at each of its next readings, in MB; none for one that does not read.
    memory: Vec<u64>,
    /// How long the check waited in all.
    waited: Duration,
}

/// A daemon of the test's own, with the record its checks keep.
#[derive(Clone)]
struct Daemon {
    spent: Arc<Mutex<Spent>>,
    record: Arc<Mutex<String>>,
}

impl Costs for Daemon {
    fn started(&self) -> io::Result<Timestamp> {
        Ok(self.with(|spent| spent.started))
    }

    fn used(&self) -> io::Result<Duration> {
        Ok(self.with(|spent| spent.used))
    }

    fn memory(&self) -> io::Result<u64> {
        let next = self.with(|spent| (!spent.memory.is_empty()).then(|| spent.memory.remove(0)));
        next.map(|mb| mb * MIB).ok_or_else(|| io::Error::other("no reading"))
    }

    fn program(&self) -> String {
        "co-0123456789ab".to_owned()
    }

    fn wait(&self, time: Duration) {
        self.with(|spent| {
            spent.waited += time;
            spent.used += time.mul_f64(spent.core);
        });
    }
}

/// What one look told, how long until the next, and why it failed.
struct Look {
    told: Vec<String>,
    next: Duration,
    failed: Option<String>,
}

impl Daemon {
    fn new() -> Daemon {
        Daemon {
            spent: Arc::new(Mutex::new(Spent {
                started: at(0),
                used: Duration::ZERO,
                core: 0.0,
                memory: Vec::new(),
                waited: Duration::ZERO,
            })),
            record: Arc::new(Mutex::new("{}".to_owned())),
        }
    }

    fn with<T>(&self, read: impl FnOnce(&mut Spent) -> T) -> T {
        read(&mut self.spent.lock().expect("what it costs"))
    }

    /// The daemon started anew at `started`.
    fn starts(&self, started: Timestamp) {
        self.with(|spent| spent.started = started);
    }

    /// A look at `now`, once it has used `used` seconds and its memory reads `memory`; the duty and its record are read
    /// anew. It works hard while the check reads, so what it used since its start counts.
    fn look(&self, now: Timestamp, used: u64, memory: &[u64]) -> Look {
        self.look_at(now, used, 1.0, memory)
    }

    /// The same of one that uses `core` of a core from now on.
    fn look_at(&self, now: Timestamp, used: u64, core: f64, memory: &[u64]) -> Look {
        self.with(|spent| {
            spent.used = Duration::from_secs(used);
            spent.core = core;
            spent.memory = memory.to_vec();
        });
        let mut duty = duty(Box::new(self.clone()));
        let mut record = self.record.lock().expect("the record");
        let mut told: ChecksTold = serde_json::from_str(&record).expect("a record");
        let tells = duty.pass(&mut told, now).expect("a pass");
        *record = serde_json::to_string(&told).expect("a record");
        Look {
            told: tells.into_iter().map(|tell| tell.text).collect(),
            next: duty.every(now),
            failed: duty.tried().first().and_then(|tried| tried.failed.clone()),
        }
    }
}

/// The duty with the one check, 250 MB and 3 % of a core once a day, over `costs`.
fn duty(costs: Box<dyn Costs>) -> Checks<System> {
    let build = tempfile::tempdir().expect("a build");
    let row =
        "[[check]]\nname = \"cost\"\nevery = \"1d\"\nto = \"team-lead\"\ndaemon_cost = { mb = 250, percent = 3 }\n";
    fs::write(build.path().join("checks.toml"), row).expect("the row");
    let tests = TestsOf {
        home: Home::at("/nowhere"),
        store: Arc::new(ReadStore::folder("/nowhere")),
        labels: Box::new(|| Ok(None)),
    };
    Checks::new(
        Check::all(&Build::at(build.path().to_owned())).expect("the check"),
        Path::new("/nowhere").to_owned(),
        System::default(),
        Env::current(),
        OwnChecks {
            tests,
            costs,
            github: Arc::new(FakeGitHub::default()),
        },
    )
}

/// The moment `hours` after the first daemon's start.
fn at(hours: u64) -> Timestamp {
    let start: Timestamp = "2026-12-08T12:00:00Z".parse().expect("a time");
    start + Duration::from_secs(hours * HOUR)
}

/// Breaks: take the largest reading; forget which bars were told as broken; or tell of one bar by the other's words.
#[test]
fn a_broken_bar_is_told_once_and_once_more_when_it_holds() {
    let daemon = Daemon::new();
    // Each day a daemon that started ten hours before the look.
    let day = |day: u64, used: u64, memory: [u64; 3]| {
        daemon.starts(at(day * 24));
        daemon.look(at(day * 24 + 10), used, &memory).told
    };
    assert!(
        day(0, 600, [251, 250, 280]).is_empty(),
        "one reading at the bar holds it"
    );
    assert_eq!(daemon.with(|spent| spent.waited), Duration::from_secs(60));
    assert_eq!(
        day(1, 600, [262, 251, 280]),
        [
            "The co daemon is over its bar: 251 MB of memory, the bar is 250. Program co-0123456789ab, up for 10 h 0 min."
        ]
    );
    assert_eq!(
        day(2, 1800, [300, 300, 300]),
        [
            "The co daemon is over its bar: 5.0 % of a core over the last 10 h 0 min, the bar is 3. Program \
          co-0123456789ab, up for 10 h 0 min."
        ],
        "the memory was told"
    );
    assert!(day(3, 1800, [300, 300, 300]).is_empty(), "both still broken");
    assert_eq!(
        day(4, 1800, [200, 200, 200]),
        [
            "The co daemon is within its bar again: 200 MB of memory, the bar is 250. Program co-0123456789ab, up for 10 h 0 \
          min."
        ]
    );
    assert_eq!(
        day(5, 360, [300, 300, 300]),
        [
            "The co daemon is over its bar: 300 MB of memory, the bar is 250. It is within its bar again: 1.0 % of a core \
          over the last 10 h 0 min, the bar is 3. Program co-0123456789ab, up for 10 h 0 min."
        ]
    );
}

/// Break: reckon every share over the daemon's whole life.
#[test]
fn a_daemon_seen_before_is_judged_by_the_time_since() {
    let daemon = Daemon::new();
    assert!(daemon.look(at(48), 600, &[100; 3]).told.is_empty());
    let told = daemon.look(at(73), 600 + 9000, &[100; 3]).told;
    assert_eq!(
        told,
        [
            "The co daemon is over its bar: 10.0 % of a core over the last 25 h 0 min, the bar is 3. Program \
          co-0123456789ab, up for 73 h 0 min."
        ]
    );
}

/// Breaks: judge a daemon from its first minute; count a look that judged nothing, and its day is lost; or look again
/// only a day later.
#[test]
fn a_fresh_daemon_is_judged_after_ten_minutes_and_then_once_a_day() {
    let daemon = Daemon::new();
    let early = daemon.look(at(0) + Duration::from_secs(400), 5, &[700; 3]);
    assert!(early.told.is_empty() && early.failed.is_none());
    assert_eq!(early.next, Duration::from_secs(200));
    assert_eq!(daemon.with(|spent| spent.waited), Duration::ZERO, "no reading is taken");

    let ten = Duration::from_secs(600);
    let judged = daemon.look(at(0) + ten, 10, &[700; 3]);
    assert!(judged.told[0].contains("over its bar: 700 MB"), "{:?}", judged.told);
    assert_eq!(judged.next, Duration::from_secs(24 * HOUR));

    assert!(
        daemon.look(at(24), 90, &[100; 3]).told.is_empty(),
        "judged under a day ago"
    );
    let held = daemon.look(at(24) + ten, 90, &[100; 3]).told;
    assert!(held[0].contains("within its bar again: 100 MB"), "{held:?}");
}

/// Breaks: count the work of a start for the daemon's usual one; pass over a young daemon that goes on so; or name another
/// time than the one its share is of.
#[test]
fn the_cost_of_a_start_breaks_no_bar_and_the_same_cost_after_it_does() {
    let ten = at(0) + Duration::from_secs(600);
    let calm = Daemon::new().look_at(ten, 120, 0.01, &[100; 3]);
    assert_eq!(calm.told, [""; 0]);
    let busy = Daemon::new().look_at(ten, 120, 0.05, &[100; 3]).told;
    assert!(
        busy[0].contains("over its bar: 5.0 % of a core over the last 0 h 1 min, the bar is 3."),
        "{busy:?}"
    );
}

/// Break: take a reading that fails for no memory at all, and the daemon always holds its bar.
#[test]
fn a_cost_that_does_not_read_is_a_failed_check_that_stays_due() {
    let daemon = Daemon::new();
    let look = daemon.look(at(2), 60, &[700]);
    assert!(look.told.is_empty());
    assert_eq!(look.failed.as_deref(), Some("what the daemon costs: no reading"));
    assert_eq!(look.next, RETRY);
    assert_eq!(daemon.look(at(2), 60, &[700; 3]).told.len(), 1);
}

/// Break: read another process, or the processor time of one thread.
#[test]
fn this_process_reads_its_own_cost() {
    let before = OwnCosts.used().expect("its processor time");
    let work = std::thread::spawn(|| (0..20_000_000_u64).fold(0, |sum, n| std::hint::black_box(sum ^ n)));
    work.join().expect("the work ends");
    assert!(OwnCosts.used().expect("its processor time") > before);
    let memory = OwnCosts.memory().expect("its memory");
    assert!((MIB / 4..16 * 1024 * MIB).contains(&memory), "{memory}");
    let started = OwnCosts.started().expect("its start");
    assert!(started <= Timestamp::now());
    assert!(OwnCosts.program().starts_with("watch"), "{}", OwnCosts.program());
}
