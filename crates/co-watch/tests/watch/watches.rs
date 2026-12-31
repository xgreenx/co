//! The watches duty: what is told of a watch, and when.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Condvar,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    Env,
    MANAGER,
    RunError,
    System,
};
use co_fixtures::{
    Program as _,
    logs::Warnings,
};
use co_sys::Used;
use co_watch::{
    duty::{
        Duty,
        Tell,
    },
    tried::Failing,
    watches::{
        Watch,
        Watches,
        WatchesTold,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

/// A watch at one minute that prints what the file `site` holds, and fails without it.
const SITE: &str = "[[watch]]\nname = \"site\"\nrun = \"show\"\nargs = [\"site\"]\nevery = \"1m\"\npatience = \"3m\"\nto = \"manager\"\n";
const NOON: &str = "2026-12-08T12:00:00Z";

/// A main checkout whose program `show` prints a file, and what the duty over it remembers.
struct Bench {
    main: TempDir,
    rows: String,
    told: WatchesTold,
    failing: Failing,
}

impl Bench {
    fn new(rows: &str) -> Bench {
        let main = tempfile::tempdir().expect("a checkout");
        let programs = main.path().join("build/checks");
        fs::create_dir_all(&programs).expect("its folder");
        let show = programs.join("show");
        show.script("#!/bin/sh\nexec /bin/cat \"$1\"\n")
            .expect("a program");
        Bench {
            main,
            rows: rows.to_owned(),
            told: WatchesTold::default(),
            failing: Failing::default(),
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.main.path().join(name)
    }

    fn duty<R>(&self, runner: R) -> Watches<R> {
        let watches = watches(self.main.path(), &self.rows).expect("the watches");
        Watches::new(watches, self.main.path().to_owned(), runner, Env::current())
    }

    /// What is told `minute` minutes after noon, by a daemon that just began, while `site` holds `text`; nothing holds a site
    /// that can't be read.
    fn told_at(&mut self, minute: i64, text: Option<&str>) -> Vec<Tell> {
        let site = self.at("site");
        match text {
            Some(text) => fs::write(site, text).expect("the site"),
            None => fs::remove_file(site).unwrap_or_default(),
        }
        let now = noon() + SignedDuration::from_mins(minute);
        let mut duty = self.duty(System::default());
        let mut tells = duty.pass(&mut self.told, now).expect("a pass");
        tells.extend(self.failing.after(MANAGER, duty.tried(), now));
        tells
    }
}

fn noon() -> Timestamp {
    NOON.parse().expect("a time")
}

fn watches(main: &Path, rows: &str) -> Result<Vec<Watch>, String> {
    let build = main.join("build");
    fs::write(build.join("watches.toml"), rows).map_err(|e| e.to_string())?;
    Watch::all(&Build::at(build)).map_err(|e| e.to_string())
}

/// The one message among `tells`.
fn one(tells: &[Tell]) -> &Tell {
    match tells {
        [tell] => tell,
        others => panic!("one message, not {others:#?}"),
    }
}

/// Each reading is made by a daemon that just began. Breaks: tell it at each reading; forget it with the daemon; or leave
/// its end untold.
#[test]
fn an_alarm_is_told_once_and_its_end_once_across_restarts() {
    let mut bench = Bench::new(SITE);
    assert_eq!(bench.told_at(0, Some("")), []);
    let began = bench.told_at(1, Some("no answer"));
    let began = one(&began);
    assert_eq!((&*began.address, began.notice), (MANAGER, false));
    assert!(began.text.contains("`site`"), "{}", began.text);
    assert!(began.text.contains("\n> no answer"), "{}", began.text);
    assert_eq!(bench.told_at(2, Some("no answer")), []);

    let over = bench.told_at(3, Some(""));
    let over = one(&over);
    assert!(over.notice);
    assert!(over.text.contains("all is well again"), "{}", over.text);
    assert_eq!(bench.told_at(4, Some("")), []);
}

/// Break: take an alarm for told while any alarm stands, and the second one is lost.
#[test]
fn another_fault_during_an_alarm_is_told_with_the_one_before() {
    let mut bench = Bench::new(SITE);
    one(&bench.told_at(0, Some("no answer")));
    let other = bench.told_at(1, Some("no disk"));
    let text = &one(&other).text;
    assert!(
        text.contains("\n> no disk") && text.contains("\n> no answer"),
        "{text}"
    );
}

/// Break: count only the readings that say the same, and a fault whose words change each time is never told.
#[test]
fn a_fault_whose_words_change_is_told_at_its_count_of_readings() {
    let mut bench = Bench::new(&format!("{SITE}times = 3\n"));
    assert_eq!(bench.told_at(0, Some("502")), []);
    assert_eq!(bench.told_at(1, Some("503")), []);
    let told = bench.told_at(2, Some("504"));
    assert!(one(&told).text.contains("\n> 504"), "{told:#?}");
}

/// Break: keep the count across a reading that is well, and two faults an hour apart are an alarm.
#[test]
fn a_reading_as_told_begins_the_count_anew() {
    let mut bench = Bench::new(&format!("{SITE}times = 2\n"));
    assert_eq!(bench.told_at(0, Some("502")), []);
    assert_eq!(bench.told_at(1, Some("")), []);
    assert_eq!(bench.told_at(2, Some("502")), []);
    one(&bench.told_at(3, Some("502")));
}

/// Breaks: take a failed reading for one that found nothing, and the alarm ends though nobody looked; tell it by the hour
/// of the other tries; or tell it at each reading.
#[test]
fn a_watch_that_cannot_read_says_so_once_and_ends_no_alarm() {
    let mut bench = Bench::new(SITE);
    one(&bench.told_at(0, Some("no answer")));
    for minute in 1..4 {
        assert_eq!(bench.told_at(minute, None), [], "at {minute}");
    }
    let blind = bench.told_at(4, None);
    let text = &one(&blind).text;
    assert!(
        text.contains("the watch `site`, which can tell no alarm"),
        "{text}"
    );
    assert_eq!(bench.told_at(5, None), []);

    let sees = bench.told_at(6, Some("no answer"));
    let text = &one(&sees).text;
    assert!(text.contains("Works again"), "{text}");
}

/// Break: leave a watch that failed due, and one at an hour runs at each pass of one at a minute.
#[test]
fn a_watch_that_fails_keeps_its_pace() {
    let hourly = SITE
        .replace("\"site\"", "\"gone\"")
        .replace("\"1m\"", "\"1h\"");
    let bench = Bench::new(&format!("{SITE}{hourly}"));
    fs::write(bench.at("site"), "").expect("the site");
    let mut duty = bench.duty(System::default());
    let mut told = WatchesTold::default();
    let mut tried_at = |minute| {
        let now = noon() + SignedDuration::from_mins(minute);
        duty.pass(&mut told, now).expect("a pass");
        assert_eq!(duty.every(now), Duration::from_secs(60));
        duty.tried().len()
    };
    assert_eq!([0, 1, 59, 60].map(&mut tried_at), [2, 1, 1, 2]);
}

/// Break: log the error as the program wrote it, and the daemon's log keeps an address with its key.
#[test]
fn neither_the_log_nor_a_message_holds_an_address_that_a_program_names() {
    let row = SITE.replace("[\"site\"]", "[\"https://node.example/KEY\"]");
    let bench = Bench::new(&row.replace("\"3m\"", "\"0s\""));
    let mut duty = bench.duty(System::default());
    let pass = || duty.pass(&mut WatchesTold::default(), noon());
    let (passed, log) = Warnings::during(pass);
    assert_eq!(passed.expect("a pass"), []);
    assert!(log.contains("a watch did not read"), "{log}");
    let told = Failing::default().after(MANAGER, duty.tried(), noon());
    let text = told.expect("a message").text;
    for said in [log, text] {
        assert!(
            !said.contains("KEY") && said.contains("<removed>"),
            "{said}"
        );
    }
}

/// Break: leave what the threads used with them, and the turn's line in the log says that it started no program.
#[test]
fn a_pass_counts_the_programs_that_it_ran() {
    let other = SITE.replace("name = \"site\"", "name = \"other\"");
    let bench = Bench::new(&format!("{SITE}{other}"));
    fs::write(bench.at("site"), "").expect("the site");
    System::tell_ended(Used::ended);
    let before = Used::so_far();
    bench
        .duty(System::default())
        .pass(&mut WatchesTold::default(), noon())
        .expect("a pass");
    assert_eq!((Used::so_far() - before).programs, 2);
}

/// Break: end the program alone, and what it left holds its output open until the deadline: one more process a minute.
#[test]
fn what_a_program_started_ends_with_it() {
    let bench = Bench::new(&SITE.replace("\"show\"", "\"leaves\""));
    bench
        .at("build/checks/leaves")
        .script("#!/bin/sh\nsleep 300 &\necho no answer\n")
        .expect("a program");
    let mut duty = bench.duty(System::default());
    let tells = duty
        .pass(&mut WatchesTold::default(), noon())
        .expect("a pass");
    assert!(one(&tells).text.contains("no answer"), "{tells:#?}");
}

/// Break: cut what a program prints at the bound of a standing, and two that differ past it are one.
#[test]
fn a_standing_past_the_bound_is_no_reading() {
    let mut bench = Bench::new(&SITE.replace("\"3m\"", "\"0s\""));
    for length in [4_001, 100_000] {
        let told = bench.told_at(0, Some(&"x".repeat(length)));
        let text = &one(&told).text;
        assert!(text.contains("over 4000 characters"), "{text}");
        bench.failing = Failing::default();
        bench.told = WatchesTold::default();
    }
}

/// A runner under which no program goes on before as many have begun.
struct Together {
    all: usize,
    begun: Mutex<usize>,
    more: Condvar,
}

impl CommandRunner for Together {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let mut begun = self.begun.lock().expect("the count");
        *begun += 1;
        self.more.notify_all();
        let (begun, waited) = self
            .more
            .wait_timeout_while(begun, Duration::from_secs(10), |begun| *begun < self.all)
            .expect("the count");
        drop(begun);
        assert!(!waited.timed_out(), "the others wait for this one's end");
        System::default().run(command)
    }
}

/// Break: run them in turn, and one that hangs holds up each other one by its whole deadline.
#[test]
fn the_watches_of_a_pass_read_side_by_side() {
    let names = ["a", "b", "c", "d", "e"];
    let rows: String = names
        .map(|name| SITE.replace("name = \"site\"", &format!("name = \"{name}\"")))
        .concat();
    let bench = Bench::new(&rows);
    fs::write(bench.at("site"), "").expect("the site");
    let mut duty = bench.duty(Together {
        all: names.len(),
        begun: Mutex::default(),
        more: Condvar::new(),
    });
    duty.pass(&mut WatchesTold::default(), noon())
        .expect("a pass");
    assert_eq!(duty.tried().len(), names.len());
}

/// Breaks: let two rows share a name, and one's end is the other's; pass over a key that is misspelt.
#[test]
fn a_table_that_names_one_twice_or_an_unknown_key_is_refused() {
    let bench = Bench::new(SITE);
    let refused =
        |rows: &str| watches(bench.main.path(), rows).expect_err("it is refused");
    assert_eq!(
        refused(&format!("{SITE}{SITE}")),
        "watches.toml: two watches are named site"
    );
    assert!(refused(&format!("{SITE}time = 2\n")).contains("time"));
    assert!(refused(&SITE.replace("\"show\"", "\"../show\"")).contains("no name"));
}
