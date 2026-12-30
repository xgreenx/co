//! How long the rows of a take may take, by their points.

use std::{
    error::Error,
    fs,
};

use co_core::{
    Build,
    TimePart,
};
use co_ledger::{
    gripes::Minutes,
    stages::{
        TimeParts,
        TimeUsed,
        WorkPart,
        WorkParts,
    },
    times::{
        TimeGiven,
        Times,
        Waits,
    },
};
use co_store::Plan;
use jiff::{
    SignedDuration,
    Timestamp,
};

type Outcome = Result<(), Box<dyn Error>>;

const TIMES: &str = "[points]\n0 = \"30m\"\n3 = \"1h\"\n5 = \"1h30m\"\n";

/// Breaks: take a missing file for a table; let points off the scale in, a text that is no time, or an unknown key.
#[test]
fn the_settings_give_each_number_of_points_a_time() -> Outcome {
    let folder = tempfile::tempdir()?;
    let read = || Times::of(&Build::at(folder.path().to_owned()));
    assert_eq!(read()?, None);
    for (part, bad) in [
        ("3 =", "4 ="),
        ("1h30m", "soon"),
        ("1h30m", "0m"),
        ("[points]", "[times]"),
    ] {
        fs::write(folder.path().join("times.toml"), TIMES.replace(part, bad))?;
        read().expect_err(bad);
    }
    fs::write(folder.path().join("times.toml"), TIMES)?;
    assert!(read()?.is_some());
    Ok(())
}

/// Breaks: take the times of today for what the file says; let a wait that is left out count for nothing; ask `[points]` of a
/// company that times its calls alone; or let in a text that is no time, no time at all, or an unknown key.
#[test]
fn the_settings_say_how_long_a_call_waits() -> Outcome {
    let folder = tempfile::tempdir()?;
    let build = Build::at(folder.path().to_owned());
    let without = Waits {
        seat: Minutes(15),
        next: Minutes(3),
        alone: Minutes(20),
        draft: Minutes(30),
        stuck: Minutes(15),
    };
    assert_eq!(Waits::of(&build)?, without);
    let write = |text: &str| fs::write(folder.path().join("times.toml"), text);
    write(TIMES)?;
    assert_eq!(Waits::of(&build)?, without);
    let waits = "[waits]\nseat = \"25m\"\ndraft = \"1h30m\"\nstuck = \"20m\"\n";
    write(waits)?;
    let written = Waits {
        seat: Minutes(25),
        draft: Minutes(90),
        stuck: Minutes(20),
        ..without
    };
    assert_eq!(Waits::of(&build)?, written);
    assert_eq!(Times::of(&build)?, None);
    for (part, bad) in [
        ("25m", "soon"),
        ("25m", "0m"),
        ("\"25m\"", "25"),
        ("seat", "chair"),
    ] {
        write(&waits.replace(part, bad))?;
        Waits::of(&build).expect_err(bad);
    }
    Ok(())
}

/// Breaks: tell the time of the first row alone; pass over a row whose points have no time, or that says no points.
#[test]
fn rows_taken_together_add_up_and_one_without_a_time_is_named() -> Outcome {
    let folder = tempfile::tempdir()?;
    fs::write(folder.path().join("times.toml"), TIMES)?;
    let times = Times::of(&Build::at(folder.path().to_owned()))?.ok_or("no times")?;
    let sentence = "Choose the way of work that delivers the task in time or earlier, with best performance and perfect or \
                    almost perfect quality.";
    for (points, minutes, without, told) in [
        (
            &["5"][..],
            90,
            &[][..],
            format!("You have 1 h 30 min to finish this task. {sentence}\n"),
        ),
        (
            &["0", "3"],
            90,
            &[],
            format!("You have 1 h 30 min to finish this task. {sentence}\n"),
        ),
        (
            &["3", "13", ""],
            60,
            &["R1", "R2"],
            format!(
                "You have 1 h to finish this task. {sentence}\n`times.toml` has no time for the points of R1, R2.\n"
            ),
        ),
        (
            &["13"],
            0,
            &["R0"],
            "`times.toml` has no time for the points of R0.\n".to_owned(),
        ),
    ] {
        let mut plan =
            "| row | owner | files | points | state |\n|---|---|---|---|---|\n"
                .to_owned();
        for (at, points) in points.iter().enumerate() {
            plan += &format!("| R{at}. bake | dev-a | r{at}.rs | {points} | open |\n");
        }

        let given = times.given(&Plan::from(plan.as_str()).rows());

        let without = without.iter().map(|&row| row.to_owned()).collect();
        assert_eq!(
            given,
            TimeGiven {
                minutes: Minutes(minutes),
                without
            },
            "{points:?}"
        );
        assert_eq!(given.to_string(), told, "{points:?}");
    }
    Ok(())
}

/// A row's time tells what it went to at the moment it is read, and the wait after its last merge as none of it. Breaks:
/// count the wait after the merge as used; leave the running part where it stood, or that of the work; or name another part
/// than the longest.
#[test]
fn a_row_s_time_tells_its_parts() -> Result<(), Box<dyn Error>> {
    let parts = TimeParts {
        work: Minutes(25),
        of_work: Some(WorkParts {
            writing: Minutes(5),
            tests: Minutes(12),
            place: Minutes(0),
            mends: Minutes(8),
        }),
        reviews: Minutes(40),
        queue: Minutes(5),
    };
    let at: Timestamp = "2026-12-24T09:00:00Z".parse()?;
    let merged = TimeUsed {
        given: Minutes(55),
        parts,
        at: at.into(),
        runs: None,
        works: None,
        merged: Some(at.into()),
    };
    assert_eq!(
        merged.at(at + SignedDuration::from_hours(8)).to_string(),
        "1 h 10 min of 55 min used: 25 min of work, 12 min of it in its own test runs, 40 min for reviews, 5 min in queues; 15 min over; merged 8 h ago"
    );
    assert_eq!(parts.longest(), TimePart::Reviews);
    let running = TimeUsed {
        runs: Some(TimePart::Queues),
        merged: None,
        ..merged
    };
    assert_eq!(
        running.at(at + SignedDuration::from_mins(50)).to_string(),
        "2 h of 55 min used: 25 min of work, 12 min of it in its own test runs, 40 min for reviews, 55 min in queues; 1 h 5 min over"
    );
    let mending = TimeUsed {
        runs: Some(TimePart::Work),
        works: Some(WorkPart::Mends),
        ..running
    };
    assert_eq!(
        mending.at(at + SignedDuration::from_mins(20)).to_string(),
        "1 h 30 min of 55 min used: 45 min of work, 28 min of it in mends after a review, 40 min for reviews, 5 min in \
         queues; 35 min over"
    );
    Ok(())
}
