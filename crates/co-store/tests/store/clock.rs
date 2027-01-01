//! How long a row took, and what that time went to, from the log of its task.

use std::{
    error::Error,
    ops::Range,
};

use co_core::{
    ChangeName,
    Event,
};
use co_store::{
    roster::{
        Change,
        Rest,
        RestEnd,
        Roster,
    },
    task::{
        Beside,
        Clock,
        Ended,
        Helped,
        Of,
        Task,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const URL: &str = "https://github.com/acme/shop/pull/12";

/// A moment of the day, as `10:05`.
fn at(clock: &str) -> Outcome<Timestamp> {
    Ok(format!("2026-12-17T{clock}:00Z").parse()?)
}

/// A line of the log: its moment, its kind, its session and its other fields.
fn line(clock: &str, kind: &str, who: &str, rest: &str) -> String {
    format!(
        r#"{{"v":1,"at":"2026-12-17T{clock}:00+00:00","kind":"{kind}","session":"local_{who}",{rest}}}"#
    )
}

fn takes(clock: &str) -> String {
    let rest =
        r#""role":"developer","member":"local_ada","name":"ada","row":"Oven","repos":[]"#;
    line(clock, "taken", "ada", rest)
}

fn links(clock: &str) -> [String; 2] {
    [
        line(clock, "pr", "ada", &format!(r#""url":"{URL}","author":"""#)),
        line(
            clock,
            "pr-row",
            "ada",
            &format!(r#""url":"{URL}","row":"Oven""#),
        ),
    ]
}

/// `who` judges the commit of `letter`s, which a developer and an architect have to approve.
fn judges(clock: &str, who: &str, role: &str, decision: &str, letter: &str) -> String {
    let sha = letter.repeat(40);
    let rest = format!(
        r#""subject":"{URL}","sha":"{sha}","role":"{role}","decision":"{decision}","checks":[],"note":"","required":[["developer"],["architect"]],"name":"{who}""#
    );
    line(clock, "verdict", who, &rest)
}

fn merges(clock: &str) -> String {
    line(
        clock,
        "settled",
        "watch",
        &format!(r#""url":"{URL}","state":"merged""#),
    )
}

fn ends(clock: &str) -> String {
    line(clock, "finished", "ada", r#""row":"Oven","results":[]"#)
}

/// The task whose log holds `lines` behind its first.
fn task(lines: impl IntoIterator<Item = String>) -> Outcome<Task> {
    let created = line(
        "09:00",
        "created",
        "lead",
        r#""title":"shop","repos":["acme/shop"]"#,
    );
    let mut events = Vec::new();
    for line in [created].into_iter().chain(lines) {
        events.push(Event::from_json(&line)?.ok_or("a kind nobody knows")?);
    }
    Ok(Task::fold("T-0001", events)?)
}

/// Ada has the row from 10:00 and Bob from 10:30. Breaks: count a rest of hers once he has the row, one of his before his take, or
/// none of hers; or let a rest that stands at a hire or at a fire end nowhere, or never.
#[test]
fn a_row_rests_with_whoever_has_it() -> Outcome {
    let bobs = takes("10:30").replace("ada", "bob");
    let task = task([takes("10:00"), bobs])?;
    let rests = |clock: &str, name: &str| -> Outcome<Change> {
        Ok(Change::Rest(Rest {
            at: at(clock)?.into(),
            name: name.to_owned(),
            by: "local_lead".to_owned(),
            why: "a test".to_owned(),
            size: None,
        }))
    };
    let back = |clock: &str, name: &str| -> Outcome<Change> {
        Ok(Change::RestEnd(RestEnd {
            at: at(clock)?.into(),
            name: name.to_owned(),
            by: "local_lead".to_owned(),
        }))
    };
    let hired = Change::Hired {
        at: at("11:00")?.into(),
        session: "local_bob".to_owned(),
        name: "bob".to_owned(),
        role: "developer".to_owned(),
        harness: "claude".to_owned(),
    };
    let fired = Change::Fired {
        at: at("11:20")?.into(),
        name: "bob".to_owned(),
    };
    let changes = [
        rests("09:50", "ada")?,
        back("10:05", "ada")?,
        rests("10:10", "bob")?,
        back("10:20", "bob")?,
        rests("10:25", "ada")?,
        rests("10:50", "bob")?,
        hired,
        rests("11:10", "bob")?,
        fired,
    ];
    let mut roster = Roster::default();
    for change in changes {
        roster = roster.after(change);
    }
    let of_row = [
        at("10:00")?..at("10:05")?,
        at("10:25")?..at("10:30")?,
        at("10:50")?..at("11:00")?,
        at("11:10")?..at("11:20")?,
    ];
    assert_eq!(roster.rests_on(&task, "Oven"), of_row);
    Ok(())
}

/// A clock in whole minutes.
trait Minutes {
    /// Its work, reviews, queue and parked time.
    fn minutes(&self) -> [i64; 4];
}

impl Minutes for Clock {
    fn minutes(&self) -> [i64; 4] {
        [self.work.whole(), self.reviews, self.queue, self.parked]
            .map(|part: SignedDuration| part.as_mins())
    }
}

/// Two rounds of reviews: the first ends in changes.
fn rounds() -> Vec<String> {
    let mut lines = vec![takes("10:00")];
    lines.extend(links("10:10"));
    lines.extend([
        judges("10:20", "ada", "developer", "approve", "a"),
        judges("10:25", "bob", "developer", "approve", "a"),
        judges("10:30", "cid", "architect", "changes", "a"),
        judges("10:35", "eve", "team-lead", "approve", "a"),
        judges("10:50", "ada", "developer", "approve", "b"),
        judges("10:55", "cid", "architect", "approve", "b"),
        judges("11:00", "bob", "developer", "approve", "b"),
        merges("11:07"),
        ends("11:30"),
    ]);
    lines
}

/// The work of a row is told apart: what its member mended after a review, their runs, the wait for a place, and the rest as
/// writing. A moment that a run and the wait for a place share is writing, and a run within a mend is the mend. Breaks: take
/// a mend for writing; count what two of them share twice, or as either; count a run behind a review as work; or call the
/// first writing of a request a mend.
#[test]
fn a_rows_work_is_told_apart_by_what_it_went_to() -> Outcome {
    let task = task(rounds())?;
    let range = |from, to| -> Outcome<_> { Ok(at(from)?..at(to)?) };
    let beside = Beside {
        tests: vec![
            range("10:02", "10:06")?,
            range("10:14", "10:18")?,
            range("10:22", "10:28")?,
            range("10:35", "10:40")?,
        ],
        places: vec![range("10:12", "10:16")?],
        ..Beside::default()
    };
    let clock = task.clock("Oven", &range("10:00", "11:07")?, &beside);
    let work = clock.work;
    let parts = [work.writing, work.tests, work.place, work.mends];
    // 10:00 to 10:20 is before the reviews, 10:30 to 10:50 the mend.
    assert_eq!(parts.map(|part| part.as_mins()), [12, 6, 2, 20]);
    let without = task.clock("Oven", &range("10:00", "11:07")?, &Beside::default());
    assert_eq!(clock.minutes(), without.minutes());
    Ok(())
}

/// Break: count the time in another task's request as the row's own work, or for ever after its merge.
#[test]
fn a_row_whose_change_joined_another_task_s_request_rests_until_the_merge() -> Outcome {
    let joins = |url: &str| format!(r#""url":"{url}","rows":["Oven"]"#);
    let task = task([
        takes("10:00"),
        line("10:10", "pr-joined", "ada", &joins(URL)),
        merges("11:07"),
    ])?;
    assert_eq!(task.rows_of(&URL.parse::<ChangeName>()?, Of::Any), ["Oven"]);
    assert!(task.prs.is_empty() && task.joined_open().next().is_none());
    let clock = task.clock("Oven", &(at("10:00")?..at("11:17")?), &Beside::default());
    assert_eq!(clock.minutes(), [20, 0, 0, 57]);
    Ok(())
}

/// Breaks: count the author's own approve as a review; keep the first round's approves for the second; let a review that
/// asks for changes go on as a wait, or a later approve of another bring the wait back; or count the time behind the merge.
#[test]
fn a_rows_time_is_told_apart_by_what_it_waited_for() -> Outcome {
    let task = task(rounds())?;

    let clock = task.clock("Oven", &(at("10:00")?..at("11:07")?), &Beside::default());

    assert_eq!(clock.minutes(), [40, 20, 7, 0]);
    assert_eq!(clock.used().as_mins(), 67);
    let week = at("11:00")?..at("12:00")?;
    let ended = Ended {
        row: "Oven",
        took: at("10:00")?,
        merged: at("11:07")?,
        at: at("11:30")?,
    };
    assert_eq!(task.ended_in(&week), [ended]);
    assert_eq!(
        task.ended_in(&(at("10:00")?..at("11:30")?)),
        [],
        "it ended later"
    );
    Ok(())
}

/// Breaks: count a repair that merged after the row's end, or the merge of the row's design as that of its work.
#[test]
fn a_repair_and_a_design_leave_the_time_of_the_row_that_ended() -> Outcome {
    let seat = format!(
        r#""url":"{URL}","importance":"design:architect","groups":[["architect"]]"#
    );
    let seat = line("10:06", "tagged", "lead", &seat);
    let repair = [links("15:00").to_vec(), vec![merges("15:07")]].concat();
    let design = [links("10:05").to_vec(), vec![seat, merges("11:20")]].concat();
    for (says, other) in [("a repair", repair), ("a design", design)] {
        let other = other
            .iter()
            .map(|line| line.replace("/pull/12", "/pull/13"));
        let mut lines = rounds();
        lines.extend(other);
        let task = task(lines)?;

        let ended = task.ended_in(&(at("11:00")?..at("12:00")?));

        let merged: Vec<Timestamp> = ended.iter().map(|ended| ended.merged).collect();
        assert_eq!(merged, [at("11:07")?], "{says}");
    }
    Ok(())
}

/// Breaks: let a wait begin at the approve of a reviewer who came before the author called; or count no wait at a commit that
/// its author never approved.
#[test]
fn a_review_begins_when_its_author_calls_for_it() -> Outcome {
    let mut lines = vec![takes("10:00")];
    lines.extend(links("10:05"));
    lines.extend([
        judges("10:10", "cid", "architect", "approve", "a"),
        judges("10:20", "ada", "developer", "approve", "a"),
        judges("10:30", "bob", "developer", "changes", "a"),
        judges("10:40", "bob", "developer", "approve", "b"),
        judges("10:50", "cid", "architect", "approve", "b"),
        merges("10:55"),
    ]);

    let clock =
        task(lines)?.clock("Oven", &(at("10:00")?..at("10:55")?), &Beside::default());

    assert_eq!(clock.minutes(), [30, 20, 5, 0]);
    Ok(())
}

/// Breaks: add up two runs that waited side by side; count a run's wait that falls into a review twice; or count what lies
/// before the take.
#[test]
fn the_waits_of_runs_count_once_and_behind_the_reviews() -> Outcome {
    let task = task(rounds())?;
    let turn = |from, to| -> Outcome<Range<Timestamp>> { Ok(at(from)?..at(to)?) };
    let turns = vec![
        turn("09:50", "10:02")?,
        turn("10:35", "10:40")?,
        turn("10:38", "10:45")?,
        turn("10:52", "10:58")?,
    ];

    let clock = task.clock(
        "Oven",
        &(at("10:00")?..at("11:07")?),
        &Beside {
            turns,
            ..Beside::default()
        },
    );

    assert_eq!(clock.minutes(), [28, 20, 19, 0]);
    Ok(())
}

/// Ada reviews a request of another task twice, and Bob does it once. Breaks: count her time on it as work on her own row;
/// take the review of another member for hers; or let a call that she answered hours later take all of those.
#[test]
fn a_row_s_time_rests_while_its_member_reviews_for_another() -> Outcome {
    let own = task([takes("10:00")])?;
    let read = |clock: &str, who: &str, taken: Option<&str>| {
        let verdict = judges(clock, who, "developer", "approve", "a");
        let taken = taken.map(|at| format!(r#","taken":"2026-12-17T{at}:00+00:00"}}"#));
        let end = taken.unwrap_or_else(|| "}".to_owned());
        format!("{}{end}", verdict.trim_end_matches('}'))
    };
    let other = task([
        read("09:55", "ada", Some("09:50")),
        read("10:20", "ada", Some("10:10")),
        read("10:30", "bob", Some("10:22")),
        read("10:35", "ada", None),
        read("14:00", "ada", Some("11:00")),
    ])?;

    let helped = Helped::of([&own, &other], at("10:00")?);
    let beside = Beside {
        helped: helped.beside(&own, "Oven"),
        ..Beside::default()
    };
    let clock = own.clock("Oven", &(at("10:00")?..at("15:00")?), &beside);

    assert_eq!(clock.minutes(), [260, 0, 0, 40]);
    assert_eq!(clock.used().as_mins(), 260);
    Ok(())
}

/// Ada helped another with a merge for ten minutes, and Bob did too. Breaks: leave the helps out; take Bob's for
/// hers; or let the ten hours she types rest her row for more than half an hour.
#[test]
fn a_row_s_time_rests_while_its_member_helps_another() -> Outcome {
    let own = task([takes("10:00")])?;
    let tells = |clock: &str, who: &str, minutes: &str| {
        let help = r#""url":"https://github.com/o/r/pull/9","name":"WHO","what":"merged main in","minutes":MANY"#;
        let help = help.replace("WHO", who).replace("MANY", minutes);
        line(clock, "pr-helped", who, &help)
    };
    let other = task([
        tells("10:20", "ada", "10"),
        tells("10:40", "bob", "10"),
        tells("11:30", "ada", "600"),
    ])?;

    let helped = Helped::of([&own, &other], at("10:00")?);

    // The newest first.
    let rests = [at("11:00")?..at("11:30")?, at("10:10")?..at("10:20")?];
    assert_eq!(helped.beside(&own, "Oven"), rests);
    Ok(())
}

/// Ada reviews for another while her own request waits for its reviews, then for its merge. Break: let her review stand before
/// those waits, which then look shorter than they were.
#[test]
fn a_review_for_another_rests_the_work_and_leaves_the_waits() -> Outcome {
    let beside = Beside {
        helped: vec![at("10:15")?..at("10:25")?, at("10:55")?..at("11:05")?],
        ..Beside::default()
    };

    let clock = task(rounds())?.clock("Oven", &(at("10:00")?..at("11:07")?), &beside);

    assert_eq!(clock.minutes(), [35, 20, 7, 5]);
    Ok(())
}

/// Break: let the time run on while nobody holds the row.
#[test]
fn a_row_that_was_let_go_stands_still_until_the_next_take() -> Outcome {
    let left = r#""name":"ada","row":"Oven","waits":["Q-0001"],"done":"","left":"","tried":"","known":"","changes":"""#;
    let task = task([
        takes("10:00"),
        line("10:15", "left", "ada", left),
        takes("11:00"),
    ])?;

    let clock = |from, until| -> Outcome<Clock> {
        Ok(task.clock("Oven", &(at(from)?..at(until)?), &Beside::default()))
    };

    assert_eq!(clock("10:00", "11:20")?.minutes(), [35, 0, 0, 45]);
    assert_eq!(
        clock("11:00", "11:20")?.minutes(),
        [20, 0, 0, 0],
        "from its second take on"
    );
    assert_eq!(
        clock("10:00", "10:45")?.minutes(),
        [15, 0, 0, 30],
        "still nobody's"
    );
    Ok(())
}

/// Links, rows that a link gains and loses, and a link by somebody else, whose rows go. Breaks: add a request behind the
/// others of a row in place of where it stands; leave it at a row that it is no longer for.
#[test]
fn a_row_tells_its_requests_as_they_tell_their_rows() -> Outcome {
    let url = |n: u64| format!("https://github.com/acme/shop/pull/{n}");
    let link = |who: &str, n| {
        line(
            "10:00",
            "pr",
            who,
            &format!(r#""url":"{}","author":"""#, url(n)),
        )
    };
    let rows = |n, first: &str, beside: &str| {
        let rest = format!(r#""url":"{}","row":"{first}","beside":[{beside}]"#, url(n));
        line("10:01", "pr-row", "ada", &rest)
    };
    let lines = [
        link("ada", 1),
        rows(1, "Door", ""),
        link("ada", 2),
        rows(2, "Oven", r#""Door""#),
        rows(1, "Oven", r#""Door""#),
        link("ada", 3),
        rows(3, "Oven", ""),
        link("eve", 2),
        rows(3, "Sign", ""),
        rows(2, "Sign", r#""Oven""#),
    ];
    for read in 1..=lines.len() {
        let task = task(lines[..read].to_vec())?;
        for row in ["Oven", "Door", "Sign", "Till"] {
            let named = task
                .requests_with_rows(Of::Work)
                .filter(|(_, rows)| rows.iter().any(|one| one == row));
            let named: Vec<_> = named.map(|(pr, _)| pr).collect();
            assert_eq!(
                task.requests_of(row, Of::Work).collect::<Vec<_>>(),
                named,
                "{row} of {task:#?}"
            );
        }
    }
    Ok(())
}
