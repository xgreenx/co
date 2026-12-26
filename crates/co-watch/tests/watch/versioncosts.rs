//! What a version costs: the meter over a part and its programs, the hour on disk across a restart, and a version's first
//! full hour against that of the version before.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
    thread,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Home,
    Sha,
    System,
    TEAM_LEAD,
    Whole as _,
    company::PROGRAM_REPOSITORY,
};
use co_fixtures::tasks::{
    linked,
    session,
};
use co_github::{
    Beside as _,
    Brought,
    GitHubError,
    Part,
    Work,
};
use co_messages::members::KeptStaff;
use co_sys::{
    ThisThread,
    Used,
};
use co_watch::{
    costs::{
        Compared,
        Cost,
        Costs,
        CostsTold,
        Hour,
        Hours,
        Ran,
        Serving,
        Table,
    },
    duty::{
        Duty as _,
        Running,
    },
    program::Program,
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::duties::Desk;

const TASK: &str = "T-0001";
const DEVELOPER: &str = "local_developer";
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// The meter is the process's own, so the tests that take from it go one after the other.
static METER: Mutex<()> = Mutex::new(());

fn meter() -> MutexGuard<'static, ()> {
    METER.lock().whole()
}

/// A program that brought request 7, which changed the duty `offers`, and request 8, which changed a test alone.
struct Changed;

impl Changed {
    fn request(n: u64) -> String {
        format!("https://github.com/{PROGRAM_REPOSITORY}/pull/{n}")
    }
}

impl Program for Changed {
    fn holds(&self, _: &Sha) -> Result<bool, GitHubError> {
        Ok(true)
    }

    fn brought(&self, before: &str) -> Result<Vec<Brought>, GitHubError> {
        if before != "aaaa" {
            return Err(GitHubError::Shape {
                what: "the copy".to_owned(),
                answer: "it lacks the commit".to_owned(),
            });
        }
        let brought = |n, file: &str| Brought {
            pr: Changed::request(n).parse().expect("a request"),
            files: vec![file.to_owned()],
        };
        Ok(vec![
            brought(7, "crates/co-watch/src/offers.rs"),
            brought(8, "crates/co-watch/tests/watch/offers.rs"),
            brought(8, "crates/co-core/src/whole.rs"),
        ])
    }
}

/// A company with a home for the hours.
struct Kitchen {
    desk: Desk,
    folder: TempDir,
}

impl Kitchen {
    fn open() -> Kitchen {
        let kitchen = Kitchen {
            desk: Desk::planned(&[]),
            folder: tempfile::tempdir().expect("a folder"),
        };
        for n in [7, 8] {
            let link = linked(&Changed::request(n));
            let by = session(DEVELOPER);
            kitchen
                .desk
                .tasks
                .append(TASK, &by, link, None)
                .expect("a link");
        }
        kitchen
    }

    fn home(&self) -> Home {
        Home::at(self.folder.path())
    }

    /// The duty of `version`, started at `until`.
    fn duty(&self, version: &str, until: Timestamp) -> Costs {
        let staff = Arc::new(KeptStaff::of(Arc::clone(self.desk.store.reading())));
        let serving = Serving {
            version: version.to_owned(),
            commit: Some("bbbb".to_owned()),
            program: Some(Arc::new(Changed)),
        };
        Costs::of(&self.home(), serving, staff, until)
    }

    fn hours(&self) -> Vec<Hour> {
        let Some(files) = fs::read_dir(self.home().hours()).ok() else {
            return Vec::new();
        };
        let files = files.map(|file| file.expect("a file").path());
        let hours = files.filter(|file| {
            file.extension()
                .is_some_and(|extension| extension == "json")
        });
        let read = |file| {
            serde_json::from_slice(&fs::read(file).expect("a file")).expect("an hour")
        };
        let mut hours: Vec<Hour> = hours.map(read).collect();
        hours.sort_by_key(|hour| hour.began);
        hours
    }

    fn keeps(&self, hour: &Hour) {
        self.home().keeps(hour);
    }
}

/// The hours of a home, as an earlier daemon left them.
trait KeepsHours {
    fn hours(&self) -> PathBuf;

    fn file(&self, hour: &Hour) -> PathBuf {
        self.hours()
            .join(format!("{} {}.json", hour.began.as_second(), hour.version))
    }

    fn keeps(&self, hour: &Hour) {
        fs::create_dir_all(self.hours()).expect("the folder");
        fs::write(self.file(hour), serde_json::to_vec(hour).expect("an hour"))
            .expect("a file");
    }
}

impl KeepsHours for Home {
    fn hours(&self) -> PathBuf {
        self.state().join("costs")
    }
}

/// The last of `hours`' version against the one before, as the files of them tell.
fn against_before(hours: &[Hour]) -> Option<Compared> {
    let folder = tempfile::tempdir().expect("a folder");
    let home = Home::at(folder.path());
    hours.iter().for_each(|hour| home.keeps(hour));
    let version = &hours.last().expect("an hour").version;
    Hours::of(&home).compared(version).expect("the hours")
}

fn at(hours: u32) -> Timestamp {
    Timestamp::UNIX_EPOCH + HOUR * hours
}

/// A full hour of `version` with `runs` runs of `co next` of `ms` each, and the duty `offers` at `core` seconds.
fn hour(version: &str, began: u32, (runs, ms): (usize, u32), core: u64) -> Hour {
    let offers = Cost {
        turns: 60,
        own_us: core * 1_000_000,
        ..Cost::default()
    };
    Hour {
        version: version.to_owned(),
        commit: Some("aaaa".to_owned()),
        began: at(began),
        served_ms: 3_600_000,
        whole: Cost::default(),
        parts: BTreeMap::from([("duty offers".to_owned(), offers)]),
        commands: BTreeMap::from([("next".to_owned(), vec![ms; runs])]),
    }
}

/// Breaks: leave out the programs, or the one that ran too long; read its time after it was waited for; count a thread
/// beside the part's for itself, or as a turn; count what follows an answer as a turn.
#[test]
fn a_part_costs_its_threads_time_and_its_programs() {
    let meter = meter();
    System::tell_ended(Used::ended);
    let run = |script: &str, within| {
        let argv = ["/bin/sh", "-c", script].map(str::to_owned);
        System::default().run(&Command::new(argv, within))
    };
    let busy = "i=0; while [ $i -lt 100000 ]; do i=$((i+1)); done";
    Part::route("kneads").does(|| {
        run(busy, MINUTE).expect("it runs");
        thread::scope(|scope| {
            let beside = scope.beside(|| run(busy, MINUTE).map(drop));
            beside.join().expect("the thread ends").expect("it runs");
        });
        run("while :; do :; done", MINUTE / 300).expect_err("it runs too long");
        Part::route("inside").does(|| Used::file(7));
    });
    Part::route("kneads").goes_on(|| Used::file(5));
    let parts = Work::take();
    let work = |name: &str| {
        parts
            .iter()
            .find(|(part, _)| part.to_string() == name)
            .map(|(_, work)| *work)
    };
    let kneads = work("route kneads").expect("the part");
    assert_eq!(
        (kneads.turns, kneads.used.programs, kneads.used.bytes),
        (1, 3, 12),
        "{kneads:?}"
    );
    assert!(
        kneads.used.children > MINUTE / 6000 && !kneads.own.is_zero(),
        "{kneads:?}"
    );
    assert_eq!(work("route inside"), None);
    drop(meter);
}

/// Breaks: leave the threads that read a program's output or wait on it to nobody; count them after the answer came, or
/// as turns; or count what such a thread does beside that work for no part.
#[test]
fn a_part_costs_the_threads_that_read_its_programs() {
    let meter = meter();
    System::count_beside(Part::counts_beside);
    let argv = ["/bin/sh", "-c", "head -c 100000000 /dev/zero"].map(str::to_owned);
    let command = Command::new(argv, MINUTE);
    let alone = Part::route("reads").does(|| {
        let before = ThisThread::used();
        let done = System::default().run(&command).expect("it runs");
        assert_eq!(done.stdout.len(), 100_000_000);
        drop(done);
        ThisThread::used() - before
    });
    let parts = Work::take();
    let reads = parts
        .iter()
        .find(|(part, _)| part.to_string() == "route reads");
    let (_, reads) = reads.expect("the part");
    assert_eq!(reads.turns, 1, "{reads:?}");
    assert!(
        reads.own > alone + Duration::from_millis(5),
        "{alone:?} of {reads:?}"
    );
    assert!(
        parts.keys().all(|part| part.to_string() != "unnamed"),
        "{parts:?}"
    );
    drop(meter);
}

/// Breaks: lose what a thread does before its part's work or after it, or where it has none; or count that work in both.
#[test]
fn what_a_thread_does_beside_its_parts_counts_for_its_name() {
    let meter = meter();
    let bakes = || {
        Used::file(1);
        Part::route("kneads").does(|| Used::file(10));
        Used::file(100);
        Part::route("kneads").does(|| Used::file(1_000));
        Used::file(10_000);
    };
    let baker = thread::Builder::new()
        .name("co baker".to_owned())
        .spawn(bakes);
    baker.expect("a thread").join().expect("it ends");
    let waits = || {
        Work::of_this_thread();
        Used::file(3);
    };
    let porter = thread::Builder::new()
        .name("co porter".to_owned())
        .spawn(waits);
    porter.expect("a thread").join().expect("it ends");
    let parts = Work::take();
    let work = |name: &str| {
        let part = parts.iter().find(|(part, _)| part.to_string() == name);
        part.map(|(_, work)| (work.turns, work.used.bytes))
    };
    assert_eq!(work("route kneads"), Some((2, 1_010)));
    assert_eq!(work("baker"), Some((0, 10_101)), "{parts:?}");
    assert_eq!(work("porter"), Some((0, 3)), "{parts:?}");
    drop(meter);
}

/// Break: take a duty's turns outside the meter.
#[test]
fn a_duty_s_turns_are_a_part() {
    let meter = meter();
    let kitchen = Kitchen::open();
    let mut running = Running::default();
    let duty = kitchen.duty("1.0", at(0));
    running.start(&kitchen.desk.duties, duty).expect("a thread");
    running.stop();
    let parts = Work::take();
    let costs = parts
        .iter()
        .find(|(part, _)| part.to_string() == "duty costs");
    assert_eq!(costs.map(|(_, work)| work.turns), Some(1), "{parts:?}");
    drop(meter);
}

/// Breaks: begin a new hour at each start; count the time the daemon was away; count another version's commands.
#[test]
fn an_hour_goes_on_after_a_restart_until_it_is_full() {
    let meter = meter();
    let kitchen = Kitchen::open();
    let mut told = CostsTold::default();
    let ran = Ran::of(&kitchen.home());
    ran.note("1.0", "next", MINUTE)
        .expect("without a daemon nothing is written");
    assert_eq!(kitchen.hours(), []);

    let mut duty = kitchen.duty("1.0", at(0));
    let mut pass = |duty: &mut Costs, now| {
        assert_eq!(duty.pass(&mut told, now).expect("a pass"), [])
    };
    pass(&mut duty, at(0) + MINUTE * 20);
    ran.note("1.0", "next", Duration::from_millis(30))
        .expect("a time");
    ran.note("0.9", "next", MINUTE).expect("a time");
    // The first look after it moves the lines aside, the second reads them.
    pass(&mut duty, at(0) + MINUTE * 21);
    pass(&mut duty, at(0) + MINUTE * 22);

    let mut again = kitchen.duty("1.0", at(5));
    pass(&mut again, at(5) + MINUTE * 38);
    pass(&mut again, at(5) + MINUTE * 40);
    let hours = kitchen.hours();
    let [full, next] = hours.as_slice() else {
        panic!("{hours:?}");
    };
    assert!(full.is_full() && !next.is_full(), "{hours:?}");
    assert_eq!((full.began, full.served_ms), (at(0), 3_600_000));
    assert_eq!(
        full.commands,
        BTreeMap::from([("next".to_owned(), vec![30])])
    );
    assert_eq!((next.began, next.served_ms), (at(5) + MINUTE * 38, 120_000));
    assert!(full.whole.own_us > 0);

    let mut later = kitchen.duty("1.0", at(24 * 40));
    pass(&mut later, at(24 * 40) + MINUTE);
    assert_eq!(kitchen.hours().len(), 1, "hours older than 30 days go");
    drop(meter);
}

/// Breaks: compare by the hour alone, or by the run alone; take the last hour
/// of the version before, not its first.
#[test]
fn a_part_is_costlier_by_the_hour_and_by_the_run() {
    let before = hour("1.0", 0, (100, 50), 100);
    let costlier = |now: Hour| {
        let hours = [before.clone(), hour("1.0", 1, (100, 50), 900), now];
        let found = against_before(&hours).expect("a version before").costlier();
        found
            .into_iter()
            .map(|one| one.what.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(costlier(hour("2.0", 2, (100, 50), 200)), ["duty offers"]);
    assert_eq!(
        costlier(hour("2.0", 2, (200, 50), 200)),
        [""; 0],
        "twice the load"
    );
    assert_eq!(
        costlier(hour("2.0", 2, (50, 50), 140)),
        [""; 0],
        "half the load"
    );
    assert_eq!(
        costlier(hour("2.0", 2, (100, 50), 130)),
        [""; 0],
        "not clearly"
    );
    assert_eq!(costlier(hour("2.0", 2, (100, 200), 100)), ["co next"]);
    assert_eq!(
        costlier(hour("2.0", 2, (10, 200), 10)),
        [""; 0],
        "too few runs"
    );

    let mut new = hour("2.0", 1, (100, 50), 40);
    new.parts = BTreeMap::from([("route fresh".to_owned(), new.parts["duty offers"])]);
    let hours = [hour("1.0", 0, (100, 50), 40), new];
    let compared = against_before(&hours).expect("a version before");
    let said: Vec<String> = compared
        .costlier()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        said,
        ["- **route fresh:** 40.0 s of processor time, none before"]
    );

    let small = [hour("1.0", 0, (100, 50), 1), hour("2.0", 1, (100, 50), 9)];
    let compared = against_before(&small).expect("a version before");
    assert_eq!(compared.costlier(), [], "eight seconds an hour are nothing");
    let alone = hour("1.0", 0, (100, 50), 1);
    assert!(against_before(&[alone]).is_none());
}

/// The one whose request changed the part hears of it, a team lead of what no request changed, each once. Breaks: tell
/// before the hour is full; tell again after a restart; tell whoever changed a test.
#[test]
fn whoever_changed_a_part_hears_that_it_costs_more() {
    let meter = meter();
    let kitchen = Kitchen::open();
    kitchen.keeps(&hour("1.0", 0, (100, 50), 100));
    kitchen.keeps(&Hour {
        served_ms: 3_600_000 - 60_000,
        whole: Cost {
            own_us: 400_000_000,
            ..Cost::default()
        },
        ..hour("2.0", 1, (100, 200), 400)
    });
    let mut told = CostsTold::default();
    let mut duty = kitchen.duty("2.0", at(2));
    let short = duty.pass(&mut told, at(2) + MINUTE / 2).expect("a pass");
    assert_eq!(short, []);
    let tells = duty.pass(&mut told, at(2) + MINUTE).expect("a pass");
    let to: BTreeMap<&str, &str> = tells
        .iter()
        .map(|tell| (&*tell.address, &*tell.text))
        .collect();
    assert_eq!(
        to.keys().copied().collect::<Vec<_>>(),
        [DEVELOPER, TEAM_LEAD],
        "{to:?}"
    );
    let developer = to[DEVELOPER];
    for part in [
        "duty offers",
        "400.0 s",
        "100.0 s",
        "4.0 times",
        &Changed::request(7),
    ] {
        assert!(developer.contains(part), "{part} in {developer}");
    }
    for other in ["co next", "the whole daemon", &Changed::request(8)] {
        assert!(!developer.contains(other), "{other} in {developer}");
    }
    let lead = to[TEAM_LEAD];
    assert!(
        lead.contains("**co next:** 200 ms") && lead.contains("**the whole daemon:**"),
        "{lead}"
    );

    assert_eq!(duty.pass(&mut told, at(4)).expect("a pass"), []);
    let mut again = kitchen.duty("2.0", at(5));
    assert_eq!(again.pass(&mut told, at(6)).expect("a pass"), []);
    drop(meter);
}

/// Breaks: keep the last version alone; keep those whose hours are gone.
#[test]
fn a_way_back_tells_nothing_again() {
    let meter = meter();
    let kitchen = Kitchen::open();
    kitchen.keeps(&hour("1.0", 0, (100, 50), 100));
    kitchen.keeps(&hour("2.0", 1, (100, 50), 400));
    kitchen.keeps(&hour("3.0", 2, (100, 50), 1600));
    let mut told = CostsTold::default();
    let mut tells = |version: &str, began: u32| {
        let mut duty = kitchen.duty(version, at(began));
        duty.pass(&mut told, at(began) + MINUTE)
            .expect("a pass")
            .len()
    };
    let told = ["2.0", "3.0", "2.0", "3.0"]
        .into_iter()
        .zip(3..)
        .map(|(version, began)| tells(version, began));
    assert_eq!(told.collect::<Vec<_>>(), [1, 1, 0, 0]);
    drop(meter);
}

/// Break: fail the pass.
#[test]
fn a_team_lead_hears_of_them_all_where_no_request_is_known() {
    let meter = meter();
    let kitchen = Kitchen::open();
    kitchen.keeps(&Hour {
        commit: Some("gone".to_owned()),
        ..hour("1.0", 0, (100, 50), 100)
    });
    kitchen.keeps(&hour("2.0", 1, (100, 50), 400));
    let mut duty = kitchen.duty("2.0", at(2));
    let tells = duty
        .pass(&mut CostsTold::default(), at(2) + MINUTE)
        .expect("a pass");
    let [tell] = tells.as_slice() else {
        panic!("{tells:?}")
    };
    assert!(
        tell.address == TEAM_LEAD && tell.text.contains("duty offers"),
        "{tell:?}"
    );
    drop(meter);
}

/// Break: compare what stands in the two files.
#[test]
fn an_hour_that_lasted_longer_counts_by_its_pace() {
    let long = |version, began, core| Hour {
        served_ms: 36_000_000,
        ..hour(version, began, (1000, 50), core)
    };
    let hours = [long("1.0", 0, 1000), hour("2.0", 10, (100, 50), 400)];
    let compared = against_before(&hours).expect("a version before");
    let said: Vec<String> = compared
        .costlier()
        .iter()
        .map(ToString::to_string)
        .collect();
    let costlier = "- **duty offers:** 400.0 s of processor time, before 100.0 s of processor time; 4.0 times as much for \
                    each command that ran";
    assert_eq!(said, [costlier]);
    let hours = [hour("1.0", 0, (100, 50), 100), long("2.0", 1, 1000)];
    let compared = against_before(&hours).expect("a version before");
    assert_eq!(compared.costlier(), []);
}

/// An hour of an earlier version may lack a number that this one counts, and the others are never opened. Breaks: ask for
/// each field; read all hours.
#[test]
fn only_the_hours_that_are_compared_are_read() {
    let kitchen = Kitchen::open();
    let home = kitchen.home();
    kitchen.keeps(&hour("1.0", 0, (100, 50), 100));
    let fewer = r#"{"version": "2.0", "served_ms": 3600000, "whole": {"own_us": 5}}"#;
    fs::write(home.file(&hour("2.0", 2, (0, 0), 0)), fewer).expect("a file");
    kitchen.keeps(&hour("3.0", 4, (100, 50), 100));
    for (version, began) in [("1.0", 1), ("2.0", 3), ("3.0", 5)] {
        fs::write(home.file(&hour(version, began, (0, 0), 0)), "no hour")
            .expect("a file");
    }
    let compared = Hours::of(&home)
        .compared("3.0")
        .expect("the hours")
        .expect("a version before");
    assert_eq!(
        (&*compared.before.version, compared.before.whole.own_us),
        ("2.0", 5)
    );
    assert_eq!(compared.now.began, at(4));
}

/// Break: sort by name.
#[test]
fn the_table_begins_with_the_dearest() {
    let mut now = hour("2.0", 1, (100, 50), 5);
    let dear = Cost {
        children_us: 9_000_000,
        ..Cost::default()
    };
    now.parts.insert("route zeta".to_owned(), dear);
    now.commands.insert("slow".to_owned(), vec![10, 900, 700]);
    let printed = Table {
        hour: now,
        compared: None,
    }
    .to_string();
    let place = |text: &str| {
        printed
            .find(text)
            .unwrap_or_else(|| panic!("{text} in {printed}"))
    };
    assert!(place("route zeta") < place("duty offers"), "{printed}");
    assert!(place("\nslow") < place("\nnext"), "{printed}");
    let slow = printed
        .lines()
        .find(|line| line.starts_with("slow"))
        .expect("a line");
    assert_eq!(
        slow.split_whitespace().collect::<Vec<_>>(),
        ["slow", "3", "700", "900"]
    );
}
