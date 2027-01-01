//! The rows for what merged requests left open: when each is written, what stands in it, and that no finding stands in two.

use std::fs;

use co_core::{
    Body,
    ChangeName,
    Fix,
    Mend,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    Repo,
    Severity,
    Tags,
    TaskId,
    Trigger,
    Verdict,
};
use co_fixtures::{
    github::FakeGitHub,
    pr,
    tasks::{
        AT,
        HEAD,
        URL,
        pull,
    },
};
use co_review::{
    leftover::Which,
    step::Seen,
};
use co_store::{
    order::{
        End,
        Subtask,
    },
    task::{
        Step,
        Tasks as _,
    },
};

use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
    approve,
    member,
};

pub(crate) const ONE: &str = pr!(21);
const PLAN: &str = "| row | owner | after | files | state | points | feature |\n|---|---|---|---|---|---|---|\n\
    | A. the gate | dev-9 (took) | | src/gate.rs | done | 1 | none |\n\
    | B. the door | free (developer) | A | src/door.rs | open | 1 | none |\n";

/// A task whose row A is built by the request [`ONE`] of the author `author`.
pub(crate) fn desk(author: &str) -> Outcome<Desk> {
    let desk = Desk::open()?;
    desk.hire("dev-9", "developer", "claude")?;
    fs::write(desk.path("plan.md"), PLAN)?;
    let linked = PrLinked {
        url: pull(ONE).into(),
        author: author.to_owned(),
    };
    desk.write_as("dev-9", linked)?;
    let named = PrRow {
        url: pull(ONE).into(),
        row: "A".into(),
        beside: Vec::new(),
    };
    desk.write_as("dev-9", named)?;
    Ok(desk)
}

/// A finding of `severity` at `place`.
pub(crate) fn finding(severity: Severity, place: &str) -> Tags {
    Tags {
        place: place.into(),
        severity: Some(severity),
        mend: None,
        goes_out: None,
        trigger: Trigger::Realistic,
        fix: Fix::Small,
        rule: "none".into(),
        text: format!("the text of\n{place} is wrong."),
    }
}

impl Desk {
    /// The peer's approve of [`ONE`] that leaves `findings` open.
    fn leaves(&self, findings: Vec<Tags>) -> Outcome {
        let left = Verdict {
            findings,
            ..approve(ONE, "developer", &["developer"])
        };
        self.write_as("peer", left)
    }

    fn merges(&self) -> Outcome {
        let merged = PrSettled {
            url: pull(ONE).into(),
            state: PrState::Merged,
        };
        self.write_as("manager", merged)
    }

    /// The row that took what a person merged over with [`ONE`] just now, by its name; none where nothing was left.
    fn left_over(&self) -> Outcome<Option<String>> {
        let change = ChangeName::from(pull(ONE));
        Ok(self.co("manager").leave_over(self.id(), &change)?)
    }

    /// The rows of findings for later that are due and go into the plan of `task` now.
    fn due_in(&self, task: &TaskId) -> Outcome<Vec<String>> {
        let due = self.co("manager").later_due()?;
        let mut manager = self.co("manager");
        let rows = manager.leave_for_later(task, Which::Due, &FakeGitHub::new())?;
        assert_eq!(due.contains(task), !rows.is_empty(), "{due:?}, {rows:?}");
        Ok(rows)
    }

    /// The rows that the daemon writes at once for the member `key`, of what waits on `repo` or on all.
    pub(crate) fn at_once(&self, key: &str, repo: Option<&Repo>) -> Outcome<Vec<String>> {
        Ok(self.co("manager").leave_all_for_later(
            &member(key).id,
            repo,
            &FakeGitHub::new(),
        )?)
    }

    /// The same of the desk's own task.
    fn due(&self) -> Outcome<Vec<String>> {
        self.due_in(self.id())
    }

    /// From now on it is a day after the merges.
    fn next_day(&mut self) -> Outcome {
        self.hours_later(24)
    }

    /// From now on it is so many hours after the first merges.
    fn hours_later(&mut self, hours: i64) -> Outcome {
        let merged: Timestamp = AT.parse()?;
        self.go_to(merged + SignedDuration::from_hours(hours));
        Ok(())
    }

    /// The review of [`ONE`] by the member `key` in `role`, which leaves `findings` open.
    fn also_leaves(&self, key: &str, role: &str, findings: Vec<Tags>) -> Outcome {
        let left = Verdict {
            findings,
            ..approve(ONE, role, &[role])
        };
        self.write_as(key, left)
    }

    /// The request `url` of dev-9 for the row `row`.
    fn requests(&self, url: &str, row: &str) -> Outcome {
        self.write_as(
            "dev-9",
            PrLinked {
                url: pull(url).into(),
                author: String::new(),
            },
        )?;
        self.write_as(
            "dev-9",
            PrRow {
                url: pull(url).into(),
                row: row.to_owned(),
                beside: Vec::new(),
            },
        )
    }

    /// The request `url` merges, and the peer left `findings` open in it.
    pub(crate) fn merges_with(&self, url: &str, findings: Vec<Tags>) -> Outcome {
        self.requests(url, "A")?;
        let left = Verdict {
            findings,
            ..approve(url, "developer", &["developer"])
        };
        self.write_as("peer", left)?;
        let merged = PrSettled {
            url: pull(url).into(),
            state: PrState::Merged,
        };
        self.write_as("manager", merged)
    }

    /// The manager puts row B first, so that a row nobody placed stands behind it.
    fn orders(&self) -> Outcome {
        let row = Subtask {
            task: self.id().clone(),
            row: "B".to_owned(),
        };
        self.co("manager").place_row(&row, End::First)?;
        Ok(())
    }

    /// The open rows of the task, in the order they are offered in.
    fn order(&self) -> Outcome<Vec<String>> {
        let order = self.co("manager").row_order(self.id())?;
        let row = |key: String| key.rsplit('/').next().unwrap_or_default().to_owned();
        Ok(order.lines.into_iter().map(|(key, ..)| row(key)).collect())
    }

    /// Writes that the row `id` is done.
    pub(crate) fn row_done(&self, id: &str) -> Outcome {
        let line = self.row_line(id);
        let done = line.replace("| open |", "| done |");
        let plan = self.file("plan.md").replace(&line, &done);
        fs::write(self.path("plan.md"), plan)?;
        Ok(())
    }

    /// The plan's line of the row `id`.
    fn row_line(&self, id: &str) -> String {
        let plan = self.file("plan.md");
        let start = format!("| {id}");
        let line = plan.lines().find(|line| line.starts_with(&start));
        line.unwrap_or_default().to_owned()
    }
}

/// `many` small findings, each in a file of its own.
fn small(many: usize) -> Vec<Tags> {
    let small = |line| finding(Severity::Low, &format!("src/lock{line}.rs:{line}"));
    (1..=many).map(small).collect()
}

/// Breaks, each in turn: write the row before the merge; write it at once, and a day of merges makes a row for each; put it
/// before the task's other rows; or write no line that names the findings, and the second pass makes a second row.
#[test]
fn what_waits_for_later_becomes_one_row_a_day_after_its_merge() -> Outcome {
    let mut desk = desk("")?;
    desk.orders()?;
    desk.leaves(vec![
        finding(Severity::Low, "src/gate.rs:3"),
        finding(Severity::Low, "src/lock.rs:9"),
    ])?;
    assert_eq!(desk.due()?, [""; 0], "it is not merged");
    desk.merges()?;
    assert_eq!(desk.due()?, [""; 0], "it merged just now");
    assert_eq!(desk.file("plan.md"), PLAN);

    desk.next_day()?;
    assert_eq!(desk.due()?, ["Later1"]);
    let line = desk.row_line("Later1");
    for part in [
        "that its reviews left for later",
        "(1) the text of src/gate.rs:3 is wrong. At `src/gate.rs:3`, found by ",
        &format!(
            "(2) the text of src/lock.rs:9 is wrong. At `src/lock.rs:9`, found by dry-peer in {ONE}."
        ),
        "| free (developer) |",
        ": src/gate.rs, src/lock.rs |",
        "| open | 1 | none |",
    ] {
        assert!(line.contains(part), "no {part:?} in {line}");
    }
    assert_eq!(desk.order()?, ["B", "Later1"]);
    let plan = desk.file("plan.md");
    assert_eq!(desk.due()?, [""; 0]);
    assert_eq!(desk.file("plan.md"), plan);
    Ok(())
}

/// Breaks: write a row before the day is over, however many wait; leave out what merged within the day; cut the row at a number;
/// give it the points of a small one; or write what merges after it before a day of its own.
#[test]
fn one_row_a_day_takes_all_that_waits() -> Outcome {
    let mut desk = desk("")?;
    desk.merges_with(ONE, small(8))?;
    assert_eq!(desk.due()?, [""; 0], "eight make no row by themselves");
    desk.hours_later(23)?;
    desk.merges_with(pr!(22), small(5))?;
    assert_eq!(desk.due()?, [""; 0]);
    desk.next_day()?;
    assert_eq!(desk.due()?, ["Later1"]);
    let line = desk.row_line("Later1");
    assert!(
        line.contains(" (13) ") && !line.contains(" (14) "),
        "{line}"
    );
    assert!(line.contains(ONE) && line.contains(pr!(22)), "{line}");
    assert!(line.contains("| open | 3 | none |"), "{line}");

    desk.hours_later(25)?;
    desk.merges_with(pr!(23), small(9))?;
    desk.hours_later(48)?;
    assert_eq!(desk.due()?, [""; 0]);
    desk.hours_later(49)?;
    assert_eq!(desk.due()?, ["Later2"]);
    Ok(())
}

/// Breaks: make a point of each finding; leave out what the second reviewer says or who it is; or join what stands at another
/// line.
#[test]
fn what_several_reviewers_say_of_one_place_is_one_point() -> Outcome {
    let mut desk = desk("")?;
    let at = |place: &str, text: &str| Tags {
        text: text.to_owned(),
        ..finding(Severity::Low, place)
    };
    desk.leaves(vec![
        at("src/gate.rs:3", "It opens."),
        at("src/gate.rs:4", "It shuts."),
    ])?;
    desk.also_leaves(
        "team-lead",
        "team-lead",
        vec![at("src/gate.rs:3", "Nobody locks it.")],
    )?;
    desk.merges()?;
    desk.next_day()?;
    assert_eq!(desk.due()?, ["Later1"]);
    let line = desk.row_line("Later1");
    for part in [
        &format!(
            "(1) dry-peer: It opens. dry-team-lead: Nobody locks it. At `src/gate.rs:3`, found by dry-peer, dry-team-lead in \
             {ONE}. (2) It shuts. At `src/gate.rs:4`, found by dry-peer in {ONE}."
        ),
        "| open | 1 | none |",
    ] {
        assert!(line.contains(part), "no {part:?} in {line}");
    }
    assert!(!line.contains("(3)"), "{line}");
    assert_eq!(
        desk.due()?,
        [""; 0],
        "the row holds both findings of the place"
    );
    Ok(())
}

/// Breaks: bring again what a finished row held in the same words; leave one out whose row is open still, or that no row held;
/// write a row for nothing; or leave out without a word.
#[test]
fn what_a_finished_row_held_stays_out() -> Outcome {
    let late = || {
        vec![
            finding(Severity::Low, "src/gate.rs:3"),
            finding(Severity::Low, "src/lock.rs:9"),
        ]
    };
    for is_done in [true, false] {
        let mut desk = desk("")?;
        desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
        desk.merges()?;
        desk.next_day()?;
        assert_eq!(desk.due()?, ["Later1"]);
        if is_done {
            desk.row_done("Later1")?;
        }
        desk.also_leaves("team-lead", "team-lead", late())?;
        desk.hours_later(48)?;
        assert_eq!(desk.due()?, ["Later2"]);
        let line = desk.row_line("Later2");
        assert!(line.contains("At `src/lock.rs:9`"), "{line}");
        assert_eq!(line.contains("At `src/gate.rs:3`"), !is_done, "{line}");
        let out = format!(
            "Left out, since {}/Later1 held the same of these places: `src/gate.rs:3` by dry-team-lead in {ONE}.",
            desk.task
        );
        assert_eq!(line.contains(&out), is_done, "{line}");
        assert_eq!(desk.due()?, [""; 0]);
    }
    let mut desk = desk("")?;
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
    desk.merges()?;
    desk.next_day()?;
    desk.due()?;
    desk.row_done("Later1")?;
    let same = vec![finding(Severity::Low, "src/gate.rs:3")];
    desk.also_leaves("team-lead", "team-lead", same)?;
    desk.hours_later(48)?;
    let plan = desk.file("plan.md");
    let mut manager = desk.co("manager");
    let rows = manager.leave_for_later(desk.id(), Which::Due, &FakeGitHub::new())?;
    assert_eq!(rows, [""; 0]);
    assert_eq!(desk.file("plan.md"), plan);
    assert_eq!(desk.co("manager").later_due()?, [], "Later1 holds it");
    Ok(())
}

/// Breaks: drop another finding of a place that a finished row mended; or bring it without the name of that row, or with that of
/// one that is open still.
#[test]
fn another_finding_of_a_mended_place_goes_into_a_row() -> Outcome {
    for is_done in [true, false] {
        let mut desk = desk("")?;
        desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
        desk.merges()?;
        desk.next_day()?;
        assert_eq!(desk.due()?, ["Later1"]);
        if is_done {
            desk.row_done("Later1")?;
        }
        let other = Tags {
            text: "it opens twice.".to_owned(),
            ..finding(Severity::Low, "src/gate.rs:3")
        };
        desk.also_leaves("team-lead", "team-lead", vec![other])?;
        desk.hours_later(48)?;
        assert_eq!(desk.due()?, ["Later2"]);
        let line = desk.row_line("Later2");
        assert!(
            line.contains("(1) it opens twice. At `src/gate.rs:3`"),
            "{line}"
        );
        let names = format!(
            "{}/Later1, which is done, held another finding of this place",
            desk.task
        );
        assert_eq!(line.contains(&names), is_done, "{line}");
    }
    Ok(())
}

/// Breaks: count the day of a review that came after the merge from the merge; or have it wait behind one that waited its day.
#[test]
fn a_review_after_the_merge_waits_a_day_of_its_own() -> Outcome {
    let mut desk = desk("")?;
    desk.merges()?;
    desk.hours_later(30)?;
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
    assert_eq!(desk.due()?, [""; 0], "it was told just now");
    desk.hours_later(53)?;
    assert_eq!(desk.due()?, [""; 0], "it waited 23 hours");
    desk.hours_later(54)?;
    assert_eq!(desk.due()?, ["Later1"]);
    Ok(())
}

/// Breaks: say it of a line that only moved, or of one whose file GitHub does not show at the review; say nothing of a line that
/// another one took, or of a file that is gone; or write no row where GitHub tells nothing.
#[test]
fn a_point_says_that_its_line_changed_since_the_review() -> Outcome {
    let mut desk = desk("")?;
    let places = [
        "src/gate.rs:2",
        "src/gate.rs:3",
        "src/gone.rs:1",
        "src/new.rs:1",
    ];
    let low = |place| finding(Severity::Low, place);
    desk.leaves(places.map(low).to_vec())?;
    desk.merges()?;
    desk.next_day()?;
    let mut github = FakeGitHub::new();
    let repo = pull(ONE).repo.to_string();
    for (path, at, text) in [
        ("src/gate.rs", HEAD, "one\ntwo\nthree\n"),
        ("src/gate.rs", "HEAD", "zero\none\nTWO\nthree\n"),
        ("src/gone.rs", HEAD, "one\n"),
        ("src/new.rs", "HEAD", "one\n"),
    ] {
        let key = (repo.clone(), path.to_owned(), at.to_owned());
        github.texts.insert(key, text.to_owned());
    }
    let rows = desk
        .co("manager")
        .leave_for_later(desk.id(), Which::Due, &github)?;
    assert_eq!(rows, ["Later1"]);
    let line = desk.row_line("Later1");
    let changed = "This line changed since the review";
    for (place, is_changed) in places.into_iter().zip([true, false, true, false]) {
        let after = line.split_once(&format!("At `{place}`")).ok_or(place)?.1;
        let point = after.split(" (").next().unwrap_or_default();
        assert_eq!(point.contains(changed), is_changed, "{place}: {line}");
    }
    Ok(())
}

/// Breaks: let a lead who asks for the row wait with the others; write it for a developer; or write the full rows of a
/// repository that nobody asked for.
#[test]
fn a_row_is_written_at_once_where_it_is_asked_for() -> Outcome {
    let desk = desk("")?;
    desk.merges_with(ONE, small(8))?;
    let elsewhere = "acme/other".parse()?;
    let rows = desk.at_once("team-lead", Some(&elsewhere))?;
    assert_eq!(rows, [""; 0]);
    let refused = desk.at_once("dev-9", None).err().ok_or("it is written")?;
    assert!(refused.to_string().contains("belongs to the"), "{refused}");
    let rows = desk.at_once("team-lead", None)?;
    assert_eq!(rows, [format!("{}/Later1", desk.task)]);
    Ok(())
}

/// Breaks: make a row of what its reviewer leaves as it is; or ask a later review to judge it.
#[test]
fn what_stays_as_it_is_goes_into_no_row() -> Outcome {
    let mut desk = desk("")?;
    let stays = Tags {
        mend: Some(Mend::Leave),
        ..finding(Severity::Low, "src/gate.rs:3")
    };
    desk.leaves(vec![stays])?;
    let task = desk.store().load(&desk.task)?;
    assert!(task.open_findings(&pull(ONE)).is_empty());
    desk.merges()?;
    desk.next_day()?;
    assert_eq!(desk.due()?, [""; 0]);
    assert_eq!(desk.left_over()?, None);
    Ok(())
}

/// Two tasks leave findings, one of which is closed by then. Breaks: write the row into the plan of the request's own task;
/// name no task in the line, and the row is looked for there; pass over a closed task; leave the standing task without the
/// repository, and nobody of it may take the row; or let the task that left them stay open for that row.
#[test]
fn a_standing_task_takes_what_all_tasks_leave() -> Outcome {
    let settings = TempDir::new()?;
    let desk = desk("")?;
    let standing: TaskId = desk.open_task("what reviews left")?.parse()?;
    let mut desk = desk.with_settings(
        settings.path(),
        "reviews.toml",
        &format!("later = \"{standing}\"\n"),
    )?;
    let sorted = Tags {
        mend: Some(Mend::Later),
        ..finding(Severity::Low, "src/gate.rs:3")
    };
    desk.leaves(vec![sorted])?;
    desk.merges()?;
    desk.row_done("B")?;
    desk.co("manager")
        .step(&desk.task, Step::Done, "finished: all merged")?;
    desk.next_day()?;
    assert_eq!(desk.due_in(&standing)?, ["Later1"]);
    let store = desk.store();
    let plan = store.plan(standing.as_str())?;
    assert_eq!(plan.of_id("Later1").count(), 1);
    let repos = &store.load(standing.as_str())?.repos;
    assert!(repos.contains(&pull(ONE).repo), "{repos:?}");
    let task = store.load(&desk.task)?;
    let held: Vec<_> = task.held_in_rows().map(|held| held.task.clone()).collect();
    assert_eq!(held, [Some(standing.clone())]);
    assert!(!task.open());
    assert_eq!(desk.due_in(&standing)?, [""; 0]);
    Ok(())
}

/// Break: write the row into a closed plan, where nobody finds it, or say nothing of it.
#[test]
fn a_closed_standing_task_takes_no_row() -> Outcome {
    let settings = TempDir::new()?;
    let desk = desk("")?;
    let standing: TaskId = desk.open_task("what reviews left")?.parse()?;
    let named = format!("later = \"{standing}\"\n");
    let mut desk = desk.with_settings(settings.path(), "reviews.toml", &named)?;
    desk.co("manager")
        .step(standing.as_str(), Step::Done, "stopped: a trial")?;
    desk.merges_with(ONE, small(1))?;
    desk.next_day()?;
    let mut manager = desk.co("manager");
    let refused = manager
        .leave_for_later(&standing, Which::Due, &FakeGitHub::new())
        .refused();
    assert!(refused.contains("is closed"), "{refused}");
    Ok(())
}

/// Breaks, each in turn: leave out a finding that a person merged over; put one for later beside it; give the row to
/// anybody; or leave it behind the task's others.
#[test]
fn what_a_person_merged_over_becomes_one_row_before_the_others() -> Outcome {
    let mut desk = desk("")?;
    desk.orders()?;
    let now = Tags {
        mend: Some(Mend::Now),
        ..finding(Severity::Low, "src/gate.rs:3")
    };
    desk.leaves(vec![
        now,
        finding(Severity::Medium, "src/wall.rs:1"),
        finding(Severity::High, "src/lock.rs:9"),
        finding(Severity::Low, "src/later.rs:1"),
    ])?;
    desk.merges()?;
    assert_eq!(desk.left_over()?.as_deref(), Some("Left21"));
    let line = desk.row_line("Left21");
    for part in [
        &format!("findings on {ONE} left open at a merge by hand."),
        "(1) high: the text of src/lock.rs:9 is wrong.",
        "(2) medium: the text of src/wall.rs:1 is wrong.",
        "(3) low: the text of src/gate.rs:3 is wrong.",
        "| dev-9 |",
        "| open | 1 | none |",
    ] {
        assert!(line.contains(part), "no {part:?} in {line}");
    }
    assert!(!line.contains("src/later.rs"), "{line}");
    assert_eq!(desk.order()?, ["Left21", "B"]);
    assert_eq!(desk.left_over()?, None);
    desk.next_day()?;
    assert_eq!(desk.due()?, ["Later1"]);
    Ok(())
}

/// Breaks: leave out what the reviews of a request found that went into the merged one; or write it once more for itself.
#[test]
fn the_findings_of_a_request_that_went_into_another_go_with_it() -> Outcome {
    let mut desk = desk("")?;
    let own = pull(pr!(20));
    let linked = PrLinked {
        url: own.clone().into(),
        author: String::new(),
    };
    desk.write_as("dev-9", linked)?;
    let left = Verdict {
        findings: vec![finding(Severity::Low, "src/lock.rs:9")],
        ..approve(pr!(20), "developer", &["developer"])
    };
    desk.write_as("peer", left)?;
    desk.co("dev-9").goes_into(&own, &pull(ONE))?;
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
    desk.merges()?;
    let task = desk.store().load(&desk.task)?;
    let left: Vec<ChangeName> = task
        .left_for_later(false)
        .into_iter()
        .map(|left| left.change)
        .collect();
    assert_eq!(left, [ChangeName::from(pull(ONE))]);
    desk.next_day()?;
    assert_eq!(desk.due()?, ["Later1"]);
    let line = desk.row_line("Later1");
    assert!(
        line.contains("`src/gate.rs:3`") && line.contains("`src/lock.rs:9`"),
        "{line}"
    );
    assert!(
        desk.store()
            .load(&desk.task)?
            .left_for_later(false)
            .is_empty()
    );
    Ok(())
}

/// Breaks: let a request go into another over a grave finding, which nobody there reads; or keep it apart for a small one.
#[test]
fn a_request_with_a_grave_finding_open_goes_into_no_other() -> Outcome {
    let desk = desk("")?;
    let own = pull(pr!(20));
    let linked = PrLinked {
        url: own.clone().into(),
        author: String::new(),
    };
    desk.write_as("dev-9", linked)?;
    let judged = |severity| Verdict {
        findings: vec![finding(severity, "src/lock.rs:9")],
        ..approve(pr!(20), "developer", &["developer"])
    };
    desk.write_as("peer", judged(Severity::Low))?;
    desk.co("dev-9").may_leave_its_reviewers(&own)?;
    desk.write_as("peer", judged(Severity::Medium))?;
    let refused = desk.co("dev-9").may_leave_its_reviewers(&own);
    let why = refused.err().ok_or("it goes")?.to_string();
    assert!(why.contains("src/lock.rs:9"), "{why}");
    Ok(())
}

/// Break: give the row the features of the request's own rows, and its author is asked how it builds each of them.
#[test]
fn the_row_of_findings_builds_no_feature() -> Outcome {
    let desk = desk("")?;
    let plan = PLAN.replace("| done | 1 | none |", "| done | 1 | Gate |");
    assert_ne!(plan, PLAN);
    fs::write(desk.path("plan.md"), plan)?;
    desk.leaves(vec![finding(Severity::Medium, "src/gate.rs:3")])?;
    desk.merges()?;
    assert_eq!(desk.left_over()?.as_deref(), Some("Left21"));
    let line = desk.row_line("Left21");
    assert!(line.contains("| open | 1 | none |"), "{line}");
    Ok(())
}

/// Breaks: leave a finding out that came after the row; name both rows alike; or give more findings than three the points
/// of one.
#[test]
fn a_finding_after_the_row_goes_into_a_row_of_its_own() -> Outcome {
    let desk = desk("")?;
    desk.leaves(vec![finding(Severity::Medium, "src/gate.rs:3")])?;
    desk.merges()?;
    assert_eq!(desk.left_over()?.as_deref(), Some("Left21"));
    let late = |line: usize| finding(Severity::Medium, &format!("src/lock.rs:{line}"));
    let left = Verdict {
        findings: (1..=4).map(late).collect(),
        ..approve(ONE, "team-lead", &["team-lead"])
    };
    desk.write_as("team-lead", left)?;
    assert_eq!(desk.left_over()?.as_deref(), Some("Left21n2"));
    let line = desk.row_line("Left21n2");
    assert!(line.contains("| open | 2 | none |"), "{line}");
    assert!(!line.contains("src/gate.rs"), "{line}");
    Ok(())
}

/// Break: name the member who linked the request as the owner.
#[test]
fn the_row_of_an_outside_author_s_request_is_for_any_developer() -> Outcome {
    let desk = desk("somebody")?;
    desk.leaves(vec![finding(Severity::Medium, "src/gate.rs:3")])?;
    desk.merges()?;
    desk.left_over()?;
    let line = desk.row_line("Left21");
    assert!(line.contains("| free (developer) |"), "{line}");
    Ok(())
}

/// Breaks, each in turn: write the row in the manager's name; close the task before the row is there; or close it over the
/// row.
#[test]
fn a_task_closes_once_the_rows_of_its_findings_are_over() -> Outcome {
    let desk = desk("")?;
    desk.leaves(vec![finding(Severity::Medium, "src/gate.rs:3")])?;
    desk.merges()?;
    let closes = || {
        let mut manager = desk.co("manager");
        manager.step(&desk.task, Step::Done, "finished: all merged")
    };
    let plan = desk.file("plan.md");
    let refused = closes().refused();
    assert!(
        refused.contains(&format!("the reviews of {ONE} left findings open")),
        "{refused}"
    );
    assert_eq!(desk.file("plan.md"), plan);

    desk.left_over()?;
    let refused = closes().refused();
    assert!(refused.contains("rows of its plan: Left21."), "{refused}");
    desk.row_done("Left21")?;
    assert!(!closes()?.open());
    Ok(())
}

/// Break: close a task whose work is done by itself before the row of its findings is there, or over that row.
#[test]
fn a_task_that_closes_by_itself_waits_for_its_findings() -> Outcome {
    let desk = desk("")?;
    desk.row_done("B")?;
    desk.leaves(vec![finding(Severity::Medium, "src/gate.rs:3")])?;
    let seen = Seen::reported(
        &desk.store().load(&desk.task)?,
        [(&pull(URL), PrState::Closed), (&pull(ONE), PrState::Merged)],
    );
    let step =
        || -> Outcome<Step> { Ok(desk.co("manager").advance(&desk.task, &seen)?.step()) };
    assert_eq!(step()?, Step::Learning);
    assert_eq!(desk.left_over()?.as_deref(), Some("Left21"));
    assert_eq!(step()?, Step::Learning);
    desk.row_done("Left21")?;
    assert_eq!(step()?, Step::Done);
    Ok(())
}

/// Break: keep a stopped task open for its findings.
#[test]
fn a_task_stops_over_its_findings() -> Outcome {
    let desk = desk("")?;
    desk.leaves(vec![finding(Severity::Medium, "src/gate.rs:3")])?;
    desk.merges()?;
    desk.co("manager")
        .step(&desk.task, Step::Done, "stopped: a trial")?;
    assert!(!desk.store().load(&desk.task)?.open());
    Ok(())
}

/// Break: write the row without its steps.
#[test]
fn the_row_comes_with_its_steps() -> Outcome {
    let desk = desk("")?;
    desk.leaves(vec![finding(Severity::Medium, "src/gate.rs:3")])?;
    desk.merges()?;
    desk.left_over()?;
    let task = desk.store().load(&desk.task)?;
    let rows: Vec<&Body> = task
        .events
        .iter()
        .map(|event| &event.body)
        .filter(|body| matches!(body, Body::Leftover(_)))
        .collect();
    assert_eq!(rows.len(), 1);
    let steps = desk
        .store()
        .text_at(&format!("{}/steps.jsonl", desk.task))?;
    let its: Vec<&str> = steps.lines().filter(|one| one.contains("Left21")).collect();
    assert!(
        matches!(its[..], [one] if one.contains("merged: the findings are mended") && !one.contains("live:")),
        "{steps}"
    );
    Ok(())
}
