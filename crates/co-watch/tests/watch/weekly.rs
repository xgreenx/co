//! The weekly runs: when a role is told of its run, what time the run covers, and what an `every` may say.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    sync::Arc,
    time::Duration,
};

use co_core::Build;
use co_messages::members::KeptStaff;
use co_run::Runs;
use co_store::{
    called::called,
    roster::{
        Change,
        Rest,
        RestEnd,
    },
};
use co_watch::{
    duty::{
        Duty,
        Passed,
    },
    weekly::{
        WeeklyError,
        WeeklyRuns,
    },
};

use crate::duties::Desk;

const TASK: &str = "T-0001";
const TIMES: &str = "[points]\n5 = \"1h\"\n";
const ROLE: &str = "process-contractor";
const FIRST: &str = "local_first";
const SECOND: &str = "local_second";
/// Tuesday 2026-12-08, the due time `tuesday 06:45` names that week.
const DUE: &str = "2026-12-08T06:45:00Z";
/// Its next one.
const NEXT: &str = "2026-12-15T06:45:00Z";

impl Desk {
    /// The duty a daemon started now holds, `ROLE` running `every`.
    fn weekly(&self, every: &str) -> Result<WeeklyRuns, WeeklyError> {
        let [build, queue] = ["build", "queue"].map(|name| self.tasks.root().join(name));
        fs::create_dir_all(&build).unwrap();
        fs::create_dir_all(&queue).unwrap();
        fs::write(build.join("times.toml"), TIMES).unwrap();
        let roles = format!(
            "[role.{ROLE}]\nbrief = \"x\"\nevery = \"{every}\"\n\n[role.developer]\n"
        );
        fs::write(build.join("roles.toml"), roles).unwrap();
        let build = Build::at(build);
        Ok(WeeklyRuns::of(
            WeeklyRuns::schedules(&build)?,
            build,
            Arc::new(KeptStaff::of(Arc::clone(self.store.reading()))),
            Arc::clone(self.store.reading()),
            Runs::at(queue).unwrap(),
        ))
    }

    /// Whom a turn at `now` told of a run by `every`, and the time each is told to cover.
    fn runs(&self, every: &str, now: &str) -> Vec<(String, String)> {
        self.at(now);
        let Passed::Told(ids) = self.duties.turn(&mut self.weekly(every).unwrap()) else {
            panic!("the turn did not run")
        };
        ids.into_iter()
            .map(|id| self.room.logged(id))
            .map(|sent| {
                assert!(sent.notice, "a run's notice asks no answer");
                let covers = sent
                    .text
                    .strip_prefix("Weekly run of ")
                    .and_then(|run| run.split_once(" due: cover "))
                    .expect("a run")
                    .1;
                let covers = covers
                    .strip_suffix(&format!(" UTC; report to the {}.", called("manager")))
                    .expect("a run");
                (sent.to.join(" "), covers.to_owned())
            })
            .collect()
    }
}

fn told(member: &str, covers: &str) -> (String, String) {
    (member.to_owned(), covers.to_owned())
}

/// Break: tell at the first pass, and a daemon with no record tells of a week that was told by hand; drop the record of
/// it, and the next week is not told.
#[test]
fn each_holder_is_told_once_at_the_due_time_from_the_one_after_the_first_pass_on() {
    let desk = Desk::new();
    desk.hire(FIRST, "first", ROLE);
    desk.hire(SECOND, "second", ROLE);
    desk.hire("local_dev", "dev", "developer");
    let every = "tuesday 06:45";
    assert_eq!(desk.runs(every, DUE), vec![]);
    assert_eq!(desk.runs(every, "2026-12-15T06:44:59Z"), vec![]);
    let week = "2026-12-08 06:45 to 2026-12-15 06:45";
    assert_eq!(
        desk.runs(every, NEXT),
        vec![told(FIRST, week), told(SECOND, week)]
    );
    assert_eq!(desk.runs(every, "2026-12-15T06:45:01Z"), vec![]);
}

/// Breaks: count a take before the week or after it; leave out what was said, or whose it is.
#[test]
fn a_run_counts_the_takes_of_its_week_and_quotes_their_answers() {
    let desk = Desk::new();
    desk.hire(FIRST, "first", ROLE);
    desk.runs("tuesday 06:45", DUE);
    let takes = [
        (
            "2026-12-08T06:44:59+00:00",
            "Early",
            ",\"because\":\"too early\"",
        ),
        (
            "2026-12-08T06:45:00+00:00",
            "Oven",
            ",\"because\":\"one\\narea\"",
        ),
        ("2026-12-10T06:45:00+00:00", "Door", ""),
        (
            "2026-12-15T06:45:00+00:00",
            "Late",
            ",\"alone\":\"too late\"",
        ),
    ];
    let mut log = OpenOptions::new()
        .append(true)
        .open(desk.tasks.root().join(TASK).join("events.jsonl"))
        .unwrap();
    for (at, row, said) in takes {
        writeln!(
            log,
            r#"{{"v":1,"at":"{at}","kind":"taken","session":"local_dev","role":"developer","member":"local_dev","name":"dev","row":"{row}","repos":[]{said}}}"#
        )
        .unwrap();
    }
    desk.at(NEXT);
    let Passed::Told(ids) = desk.duties.turn(&mut desk.weekly("tuesday 06:45").unwrap())
    else {
        panic!("the turn did not run")
    };
    let text = desk.room.logged(ids[0]).text;
    let (_, takes) = text.split_once("\n\n").expect("the takes");
    let counted = "Rows taken in that time: 2. Answers that takes asked for: 1 for several rows past the aim of points, 0 \
                   for less though others fitted, 0 for a big row kept whole.";
    assert_eq!(
        takes,
        format!("{counted}\n- past the aim: {TASK} Oven, dev: one area")
    );
}

/// Breaks: count a row that ended before the week; leave out the time behind the merge, or whether the row kept its time; or count
/// the hour that its member rested.
#[test]
fn a_run_counts_the_times_of_the_rows_that_ended_in_its_week() {
    let desk = Desk::new();
    desk.hire(FIRST, "first", ROLE);
    desk.runs("tuesday 06:45", DUE);
    let folder = desk.tasks.root().join(TASK);
    let plan = "| row | owner | files | points | state |\n|---|---|---|---|---|\n\
                | Oven. bake | dev | a.rs | 5 | done |\n| Door. open | dev | b.rs | 5 | done |\n| Old. gone | dev | c.rs | 5 | done |\n| Shed. roof | dev | d.rs | 5 | done |\n";
    fs::write(folder.join("plan.md"), plan).unwrap();
    let mut log = OpenOptions::new()
        .append(true)
        .open(folder.join("events.jsonl"))
        .unwrap();
    for (row, number, took, merged, ended) in [
        ("Old", 1, "01T10:00", "01T10:10", "01T10:20"),
        ("Oven", 2, "09T10:00", "09T10:50", "09T11:00"),
        ("Door", 3, "09T10:00", "09T12:00", "09T12:30"),
        ("Shed", 4, "10T10:00", "10T13:00", "10T14:00"),
    ] {
        let url = format!("https://github.com/acme/shop/pull/{number}");
        for (at, kind, rest) in [
            (
                took,
                "taken",
                format!(
                    r#""role":"developer","member":"local_dev","name":"dev","row":"{row}","repos":[]"#
                ),
            ),
            (took, "pr", format!(r#""url":"{url}","author":"""#)),
            (took, "pr-row", format!(r#""url":"{url}","row":"{row}""#)),
            (
                merged,
                "settled",
                format!(r#""url":"{url}","state":"merged""#),
            ),
            (ended, "finished", format!(r#""row":"{row}","results":[]"#)),
        ] {
            writeln!(
                log,
                r#"{{"v":1,"at":"2026-12-{at}:00+00:00","kind":"{kind}","session":"local_dev",{rest}}}"#
            )
            .unwrap();
        }
    }
    let [rests, back] =
        ["10:30", "11:30"].map(|at| format!("2026-12-09T{at}:00+00:00").parse().unwrap());
    let rest = Rest {
        at: rests,
        name: "dev".to_owned(),
        by: FIRST.to_owned(),
        why: "a test".to_owned(),
        size: None,
    };
    desk.roster(Change::Rest(rest), "rest");
    let end = RestEnd {
        at: back,
        name: "dev".to_owned(),
        by: FIRST.to_owned(),
    };
    desk.roster(Change::RestEnd(end), "rest");
    desk.at(NEXT);
    let Passed::Told(ids) = desk.duties.turn(&mut desk.weekly("tuesday 06:45").unwrap())
    else {
        panic!("the turn did not run")
    };
    let text = desk.room.logged(ids[0]).text;
    let (_, times) = text
        .split_once("Rows that ended with a merge in that time")
        .expect("the times");
    assert_eq!(
        times,
        ", by points. Each time is the middle one of its rows:\n- 5 points, given 1 h: 2 of 3 in time; used 1 h, of it 1 h \
         of work, 0 min for reviews, 0 min in a queue; 30 min from the merge to the end"
    );
}

/// Break: cover the last week alone, and the weeks a daemon was down for are in no run.
#[test]
fn a_late_run_is_told_once_and_covers_every_week_missed() {
    let desk = Desk::new();
    desk.hire(FIRST, "first", ROLE);
    desk.runs("tuesday 06:45", DUE);
    let missed = "2026-12-08 06:45 to 2026-12-29 06:45";
    assert_eq!(
        desk.runs("tuesday 06:45", "2026-12-31T10:00:00Z"),
        vec![told(FIRST, missed)]
    );
    assert_eq!(desk.runs("tuesday 06:45", "2026-12-31T10:05:00Z"), vec![]);
}

/// Break: record a due time told to nobody, and the week without a holder is in no run.
#[test]
fn a_run_nobody_holds_stays_due() {
    let desk = Desk::new();
    desk.runs("tuesday 06:45", DUE);
    assert_eq!(desk.runs("tuesday 06:45", NEXT), vec![]);
    desk.hire(FIRST, "first", ROLE);
    let both = "2026-12-08 06:45 to 2026-12-22 06:45";
    assert_eq!(
        desk.runs("tuesday 06:45", "2026-12-22T06:45:00Z"),
        vec![told(FIRST, both)]
    );
}

/// Break: count the wait from the pass, not from the due time, and each run comes later than the last.
#[test]
fn the_next_pass_is_at_the_next_due_time() {
    let desk = Desk::new();
    let runs = desk.weekly("tuesday 06:45").unwrap();
    let wait = |now: &str| runs.every(now.parse().unwrap());
    assert_eq!(wait("2026-12-15T06:44:00Z"), Duration::from_secs(60));
    assert_eq!(wait(NEXT), Duration::from_secs(7 * 24 * 60 * 60));
}

/// Any case of a weekday's name reads; a day or a time that is none is refused with its text.
#[test]
fn an_every_that_is_no_weekly_time_is_refused_by_its_text() {
    let desk = Desk::new();
    assert!(desk.weekly("Tuesday 06:45").is_ok());
    for every in [
        "someday 06:45",
        "tuesday",
        "tuesday 24:45",
        "tuesday 06:45 CET",
    ] {
        let refused = desk
            .weekly(every)
            .err()
            .expect("no weekly time")
            .to_string();
        assert!(
            refused.starts_with(&format!("every `{every}` is no weekday and UTC time")),
            "{refused}"
        );
    }
}
