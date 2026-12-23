//! The drill duty: what each pass tells of the nights in the drill's history, and when the next pass is.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;
use std::slice;
use std::time::Duration;

use co_core::TEAM_LEAD;
use co_messages::messages::record::Wake;
use co_watch::drillwatch::{DrillTold, DrillWatch};
use co_watch::duty::{Duty, Tell};
use jiff::Timestamp;
use jiff::tz::{TimeZone, offset};
use tempfile::TempDir;

/// The drill's folder with its history, read two hours east of UTC.
struct Drill {
    folder: TempDir,
    duty: DrillWatch,
    told: DrillTold,
}

impl Drill {
    fn new() -> Drill {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let history = folder.path().join("history.txt");
        let zone = TimeZone::fixed(offset(2));
        Drill {
            folder,
            duty: DrillWatch { history, zone },
            told: DrillTold::default(),
        }
    }

    /// Appends `text` to the history.
    fn writes(&self, text: &str) {
        let mut history = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.duty.history)
            .expect("the history opens");
        history.write_all(text.as_bytes()).expect("the history is written");
    }

    /// Appends the line of a night of `day` that passed.
    fn passes(&self, day: &str) {
        self.writes(&format!("{day} co-1a2b exit=0 step=done wake=ok minutes=1\n"));
    }

    /// Appends the line of a night of `day` that failed, its folder holding `log`; the message it brings.
    fn fails(&self, day: &str, log: &str) -> Tell {
        let kept = self.folder.path().join(format!("n.{day}"));
        fs::create_dir(&kept).expect("the night's folder");
        fs::write(kept.join("drill.log"), log).expect("the night's log");
        let kept = kept.display();
        self.writes(&format!(
            "{day} co-1a2b exit=1 step=daemon wake=none minutes=0 kept={kept}\n"
        ));
        let last = log.lines().last().expect("a log line");
        let text = format!(
            "The nightly drill of {day} failed at step `daemon` on co-1a2b:\n{last}\nThe night's folder: {kept}"
        );
        Tell::notice(TEAM_LEAD, text, Wake::Now)
    }

    /// What a pass at `now` tells.
    fn pass(&mut self, now: &str) -> Vec<Tell> {
        self.duty
            .pass(&mut self.told, at(now))
            .expect("the pass reads the history")
    }
}

fn at(time: &str) -> Timestamp {
    time.parse().expect("a time")
}

/// Break: `told.lines` left as it was, and the second pass tells the night again.
#[test]
fn a_failed_night_is_told_once_with_its_step_and_last_line() {
    let mut drill = Drill::new();
    drill.passes("2026-12-19");
    assert_eq!(drill.pass("2026-12-19T02:02:00Z"), []);

    let red = drill.fails("2026-12-20", "gate on\ndrill: daemon: the daemon serves no socket\n");

    assert_eq!(drill.pass("2026-12-20T02:01:00Z"), [red]);
    assert_eq!(drill.pass("2026-12-20T03:00:00Z"), []);
}

/// Break: the first pass reading from line 0, and nights long past are told.
#[test]
fn the_first_pass_tells_the_last_night_alone() {
    let mut drill = Drill::new();
    drill.fails("2026-12-20", "drill: daemon: old\n");
    let last = drill.fails("2026-12-21", "drill: daemon: new\n");

    assert_eq!(drill.pass("2026-12-21T02:01:00Z"), [last]);
}

/// Break: the text read past its last newline, and the half line is counted as read, its night never told.
#[test]
fn a_line_still_being_written_waits_for_its_end() {
    let mut drill = Drill::new();
    drill.passes("2026-12-19");
    drill.pass("2026-12-19T02:02:00Z");

    drill.writes("2026-12-20 co-1a2b exit=1 ");
    assert_eq!(drill.pass("2026-12-20T02:01:00Z"), []);
    drill.writes("step=gate wake=none minutes=0\n");

    let text = "The nightly drill of 2026-12-20 failed at step `gate` on co-1a2b:\nit kept no folder";
    assert_eq!(
        drill.pass("2026-12-20T02:01:01Z"),
        [Tell::notice(TEAM_LEAD, text, Wake::Now)]
    );
}

/// 05:00 is 03:00 UTC here. Break: the day read in UTC's hours, or `told.missed` never set.
#[test]
fn a_day_with_no_night_by_five_is_told_once() {
    let mut drill = Drill::new();
    drill.passes("2026-12-19");
    assert_eq!(drill.pass("2026-12-20T02:59:59Z"), []);

    let tells = drill.pass("2026-12-20T03:00:00Z");

    let [told] = tells.as_slice() else {
        panic!("one message, not {tells:?}");
    };
    assert_eq!((told.address.as_str(), told.notice), (TEAM_LEAD, true));
    assert!(
        told.text
            .starts_with("The nightly drill of 2026-12-20 left no line in ")
    );
    assert!(told.text.contains(" by 05:00: "));
    assert_eq!(drill.pass("2026-12-20T04:00:00Z"), []);
}

/// Break: take a history that is not there for an empty one, and a company without a drill hears of it each day.
#[test]
fn a_company_that_never_had_a_history_hears_of_no_drill() {
    let mut drill = Drill::new();

    assert_eq!(drill.pass("2026-12-20T03:00:00Z"), []);
    assert_eq!(drill.duty.follows(), Vec::<PathBuf>::new());
}

/// Break: take every history that is not there for one that never was, and nobody hears that the drill's folder went.
#[test]
fn a_history_that_is_gone_is_told_as_a_missed_night() {
    let mut drill = Drill::new();
    drill.passes("2026-12-19");
    assert_eq!(drill.pass("2026-12-20T02:59:59Z"), []);
    fs::remove_file(&drill.duty.history).expect("the history goes");

    let tells = drill.pass("2026-12-20T03:00:00Z");

    assert_eq!(tells.len(), 1, "{tells:?}");
}

/// Break: `every` counting a day from now, and a pass after a night's line puts off the look at 05:00.
#[test]
fn the_next_pass_is_at_five() {
    let drill = Drill::new();
    drill.passes("2026-12-19");
    let duty = &drill.duty;
    let wait = |now: &str| duty.every(at(now));

    assert_eq!(wait("2026-12-20T02:01:00Z"), Duration::from_secs(59 * 60));
    assert_eq!(wait("2026-12-20T03:00:00Z"), Duration::from_secs(24 * 60 * 60));
    assert_eq!(duty.follows(), slice::from_ref(&duty.history));
}
