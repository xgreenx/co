//! The check of what the daemon itself costs: when it is judged, by what, and what is told.

use std::{
    fs,
    io,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Build,
    Env,
    Home,
    System,
};
use co_fixtures::github::FakeGitHub;
use co_store::store::ReadStore;
use co_watch::{
    checks::{
        Check,
        Checks,
        ChecksTold,
        Costs,
        OwnChecks,
        OwnCosts,
        TestsOf,
        Worked,
    },
    costs::{
        Cost,
        Stretch,
    },
    duty::{
        Duty as _,
        RETRY,
    },
};
use jiff::Timestamp;
use serde::Deserialize;

use crate::duties::store_id;

const HOUR: u64 = 3600;
const MIB: u64 = 1024 * 1024;

/// What a daemon costs, as the test sets it.
struct Spent {
    started: Timestamp,
    /// What it worked in the hours since it was last judged.
    worked: Worked,
    /// Since when it was asked for that, each time.
    since: Vec<Timestamp>,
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
    /// The bars it is judged by: MB of memory, and its work for each thousand commands.
    bars: (u64, &'static str),
}

impl Costs for Daemon {
    fn started(&self) -> io::Result<Timestamp> {
        Ok(self.with(|spent| spent.started))
    }

    fn worked(&self, since: Timestamp) -> io::Result<Worked> {
        Ok(self.with(|spent| {
            spent.since.push(since);
            spent.worked
        }))
    }

    fn memory(&self) -> io::Result<u64> {
        let next =
            self.with(|spent| (!spent.memory.is_empty()).then(|| spent.memory.remove(0)));
        next.map(|mb| mb * MIB)
            .ok_or_else(|| io::Error::other("no reading"))
    }

    fn program(&self) -> String {
        "co-0123456789ab".to_owned()
    }

    fn wait(&self, time: Duration) {
        self.with(|spent| spent.waited += time);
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
                worked: Worked::default(),
                since: Vec::new(),
                memory: Vec::new(),
                waited: Duration::ZERO,
            })),
            record: Arc::new(Mutex::new("{}".to_owned())),
            bars: (250, "25s"),
        }
    }

    fn with<T>(&self, read: impl FnOnce(&mut Spent) -> T) -> T {
        read(&mut self.spent.lock().expect("what it costs"))
    }

    /// The daemon started anew at `started`.
    fn starts(&self, started: Timestamp) {
        self.with(|spent| spent.started = started);
    }

    /// A look at `now`, once it worked `own` seconds for ten thousand commands and its memory reads `memory`; the duty and
    /// its record are read anew.
    fn look(&self, now: Timestamp, own: u64, memory: &[u64]) -> Look {
        self.look_over(now, own, 10_000, memory)
    }

    /// The same for so many `commands`.
    fn look_over(
        &self,
        now: Timestamp,
        own: u64,
        commands: usize,
        memory: &[u64],
    ) -> Look {
        self.with(|spent| {
            spent.worked = Worked {
                own: Duration::from_secs(own),
                commands,
            };
            spent.memory = memory.to_vec();
        });
        let mut duty = duty(self.bars, Box::new(self.clone()));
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

/// The duty with the one check, once a day by `mb` of memory and `work` for each thousand commands, over `costs`.
fn duty((mb, work): (u64, &str), costs: Box<dyn Costs>) -> Checks<System> {
    let build = tempfile::tempdir().expect("a build");
    let row = format!(
        "[[check]]\nname = \"cost\"\nevery = \"1d\"\nto = \"team-lead\"\n\
         daemon_cost = {{ mb = {mb}, thousand_commands = \"{work}\", percent = 3 }}\n"
    );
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
    let day = |day: u64, own: u64, memory: [u64; 3]| {
        daemon.starts(at(day * 24));
        daemon.look(at(day * 24 + 10), own, &memory).told
    };
    let up = "Program co-0123456789ab, up for 10 h 0 min.";
    let worked = |each: &str| {
        format!(
            "{each} s of processor time for each thousand of 10000 commands, the bar is 25 s"
        )
    };
    assert!(
        day(0, 250, [251, 250, 280]).is_empty(),
        "one reading at the bar holds it"
    );
    assert_eq!(daemon.with(|spent| spent.waited), Duration::from_secs(60));
    assert_eq!(
        day(1, 200, [262, 251, 280]),
        [format!(
            "The co daemon is over its bar: 251 MB of memory, the bar is 250. {up}"
        )]
    );
    assert_eq!(
        day(2, 341, [300, 300, 300]),
        [format!(
            "The co daemon is over its bar: {}. {up}",
            worked("34.1")
        )],
        "the memory was told"
    );
    assert!(day(3, 341, [300, 300, 300]).is_empty(), "both still broken");
    assert_eq!(
        day(4, 341, [200, 200, 200]),
        [format!(
            "The co daemon is within its bar again: 200 MB of memory, the bar is 250. {up}"
        )]
    );
    assert_eq!(
        day(5, 200, [300, 300, 300]),
        [format!(
            "The co daemon is over its bar: 300 MB of memory, the bar is 250. It is within its bar again: {}. {up}",
            worked("20.0")
        )]
    );
}

/// Breaks, each in turn: go by how the last look ended, whatever its bar was; forget the bar where too little work leaves it
/// unjudged; or tell of a bar once more that did not change.
#[test]
fn a_changed_bar_is_judged_anew() {
    let mut daemon = Daemon::new();
    daemon.bars = (400, "50s");
    assert_eq!(daemon.look(at(10), 420, &[300; 3]).told, [""; 0]);
    daemon.bars = (250, "40s");
    let told = daemon.look(at(34), 420, &[300; 3]).told;
    assert!(
        told[0].contains("300 MB of memory, the bar is 250"),
        "{told:?}"
    );
    assert!(told[0].contains("42.0 s"), "{told:?}");
    assert_eq!(daemon.look(at(58), 420, &[300; 3]).told, [""; 0]);

    daemon.bars = (250, "25s");
    assert_eq!(daemon.look_over(at(82), 1, 999, &[300; 3]).told, [""; 0]);
    let told = daemon.look(at(106), 420, &[300; 3]).told;
    assert!(told[0].contains("over its bar: 42.0 s"), "{told:?}");
    daemon.bars = (300, "25s");
    let told = daemon.look(at(130), 420, &[300; 3]).told;
    assert!(told[0].contains("within its bar again: 300 MB"), "{told:?}");
}

/// Breaks: judge the work of a night by its few commands; or take such a night for a bar that holds again.
#[test]
fn too_few_commands_leave_the_bar_of_the_work_as_it_was() {
    let daemon = Daemon::new();
    let memory = [100; 3];
    assert_eq!(daemon.look_over(at(10), 900, 999, &memory).told, [""; 0]);
    let told = daemon.look_over(at(34), 26, 1000, &memory).told;
    assert!(told[0].contains("over its bar: 26.0 s"), "{told:?}");
    assert_eq!(daemon.look_over(at(58), 1, 999, &memory).told, [""; 0]);
    let told = daemon.look_over(at(82), 25, 1000, &memory).told;
    assert!(told[0].contains("within its bar again: 25.0 s"), "{told:?}");
}

/// Break: count from the last look, and a company with few commands a day never has the work judged.
#[test]
fn work_that_was_too_little_to_judge_counts_at_the_next_look() {
    let daemon = Daemon::new();
    let mut told = 0;
    for (day, commands) in [(1, 600), (2, 1200), (3, 600)] {
        told += daemon
            .look_over(at(day * 24), 60, commands, &[100; 3])
            .told
            .len();
    }
    assert_eq!(told, 1, "the second look judged both days");
    assert_eq!(
        daemon.with(|spent| spent.since.clone()),
        [at(0), at(0), at(48)]
    );
}

/// The record of this check as the version before reads it.
#[derive(Debug, PartialEq, Deserialize)]
struct Before {
    judged: Timestamp,
    started: Timestamp,
    used_ms: u64,
    memory_over: bool,
    core_over: bool,
}

/// Break: leave out what that version needs, and after a step back it reads the record of no check.
#[test]
fn the_record_reads_in_the_version_before() {
    let daemon = Daemon::new();
    daemon.look(at(10), 341, &[300; 3]);
    let record = daemon.record.lock().expect("the record").clone();
    let kept = record
        .find("{\"judged\"")
        .and_then(|begin| record.get(begin..))
        .expect("how it stood");
    let kept = kept.split_inclusive('}').next().expect("its end");
    let kept: Before = serde_json::from_str(kept).expect("it reads");
    let stood = Before {
        judged: at(10),
        started: at(0),
        used_ms: 0,
        memory_over: true,
        core_over: true,
    };
    assert_eq!(kept, stood);
}

/// The settings of an earlier version hold `percent` alone. Break: refuse them, and the daemon starts without its checks.
#[test]
fn the_bar_of_an_earlier_version_reads() {
    let build = tempfile::tempdir().expect("a build");
    let row = "[[check]]\nname = \"cost\"\nevery = \"1d\"\nto = \"team-lead\"\n\
               daemon_cost = { mb = 250, percent = 3 }\n";
    fs::write(build.path().join("checks.toml"), row).expect("the row");
    let checks = Check::all(&Build::at(build.path().to_owned())).expect("the check");
    assert_eq!(checks.len(), 1);
}

/// Breaks: leave out the hours of an earlier version; count one that began before; or count the programs that the daemon
/// started.
#[test]
fn the_work_is_that_of_the_hours_that_began_since() {
    let home = tempfile::tempdir().expect("a home");
    let home = Home::at(home.path());
    let folder = home.state_dir(&store_id('1')).join("costs");
    fs::create_dir_all(&folder).expect("the folder");
    let hour = |hours: u64, version: &str, own_us: u64, runs: usize| {
        let hour = Stretch {
            version: version.to_owned(),
            began: at(hours),
            whole: Cost {
                own_us,
                children_us: 7_000_000,
                ..Cost::default()
            },
            commands: [("msg send".to_owned(), vec![9; runs])].into(),
            ..Stretch::default()
        };
        let file = folder.join(format!("{} {version}.json", at(hours).as_second()));
        fs::write(file, serde_json::to_string(&hour).expect("an hour"))
            .expect("the hour");
    };
    hour(1, "main at a", 1_000_000, 1);
    hour(2, "main at a", 2_000_000, 20);
    hour(3, "main at b", 3_000_000, 300);
    let costs = OwnCosts::of(&home, &store_id('1'));
    let worked = costs.worked(at(2)).expect("the hours read");
    let own = Duration::from_secs(5);
    assert_eq!(worked, Worked { own, commands: 320 });
}

/// Breaks: judge a daemon from its first minute; count a look that judged nothing, and its day is lost; or look again
/// only a day later.
#[test]
fn a_fresh_daemon_is_judged_after_ten_minutes_and_then_once_a_day() {
    let daemon = Daemon::new();
    let early = daemon.look(at(0) + Duration::from_secs(400), 5, &[700; 3]);
    assert!(early.told.is_empty() && early.failed.is_none());
    assert_eq!(early.next, Duration::from_secs(200));
    assert_eq!(
        daemon.with(|spent| spent.waited),
        Duration::ZERO,
        "no reading is taken"
    );

    let ten = Duration::from_secs(600);
    let judged = daemon.look(at(0) + ten, 10, &[700; 3]);
    assert!(
        judged.told[0].contains("over its bar: 700 MB"),
        "{:?}",
        judged.told
    );
    assert_eq!(judged.next, Duration::from_secs(24 * HOUR));

    assert!(
        daemon.look(at(24), 90, &[100; 3]).told.is_empty(),
        "judged under a day ago"
    );
    let held = daemon.look(at(24) + ten, 90, &[100; 3]).told;
    assert!(held[0].contains("within its bar again: 100 MB"), "{held:?}");
}

/// Break: take a reading that fails for no memory at all, and the daemon always holds its bar.
#[test]
fn a_cost_that_does_not_read_is_a_failed_check_that_stays_due() {
    let daemon = Daemon::new();
    let look = daemon.look(at(2), 60, &[700]);
    assert!(look.told.is_empty());
    assert_eq!(
        look.failed.as_deref(),
        Some("what the daemon costs: no reading")
    );
    assert_eq!(look.next, RETRY);
    assert_eq!(daemon.look(at(2), 60, &[700; 3]).told.len(), 1);
}

/// Break: read another process.
#[test]
fn this_process_reads_its_own_cost() {
    let own = OwnCosts::of(&Home::at("/nowhere"), &store_id('0'));
    let memory = own.memory().expect("its memory");
    assert!((MIB / 4..16 * 1024 * MIB).contains(&memory), "{memory}");
    let started = own.started().expect("its start");
    assert!(started <= Timestamp::now());
    assert!(own.program().starts_with("watch"), "{}", own.program());
}
