//! The row for what a merged request left open: what stands in it, and that no finding stands in two.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::{
    Body,
    ChangeName,
    Fix,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    Severity,
    Tags,
    Trigger,
    Verdict,
};
use co_fixtures::{
    pr,
    tasks::{
        URL,
        pull,
    },
};
use co_review::step::Seen;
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

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
    approve,
};

const ONE: &str = pr!(21);
const PLAN: &str = "| row | owner | after | files | state | points | feature |\n|---|---|---|---|---|---|---|\n\
    | A. the gate | dev-9 (took) | | src/gate.rs | done | 1 | none |\n\
    | B. the door | free (developer) | A | src/door.rs | open | 1 | none |\n";

/// A task whose row A is built by the request [`ONE`] of the author `author`.
fn desk(author: &str) -> Outcome<Desk> {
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
fn finding(severity: Severity, place: &str) -> Tags {
    Tags {
        place: place.into(),
        severity: Some(severity),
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

    /// The rows that took [`ONE`]'s open findings just now, by their names; none where nothing was left.
    fn left_over(&self) -> Outcome<Option<String>> {
        self.left_over_of(ONE)
    }

    /// The same of the request `url`.
    fn left_over_of(&self, url: &str) -> Outcome<Option<String>> {
        let change = ChangeName::from(pull(url));
        let rows = self.co("manager").leave_over(self.id(), &change)?;
        Ok((!rows.is_empty()).then(|| rows.join(", ")))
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

    /// The request `url` merges, and `by` left `findings` open in it. Answers the rows that took them.
    fn merges_with(
        &self,
        url: &str,
        by: &str,
        findings: Vec<Tags>,
    ) -> Outcome<Option<String>> {
        self.merges_for((url, "A"), by, findings)
    }

    /// The same of the request `url` for the row `row`.
    fn merges_for(
        &self,
        (url, row): (&str, &str),
        by: &str,
        findings: Vec<Tags>,
    ) -> Outcome<Option<String>> {
        self.requests(url, row)?;
        let left = Verdict {
            findings,
            ..approve(url, "developer", &["developer"])
        };
        self.write_as(by, left)?;
        let merged = PrSettled {
            url: pull(url).into(),
            state: PrState::Merged,
        };
        self.write_as("manager", merged)?;
        self.left_over_of(url)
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
    fn row_done(&self, id: &str) -> Outcome {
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

/// Breaks, each in turn: write the row before the merge; put it before the task's other rows; or write no line that names
/// the findings, and the second pass makes a second row.
#[test]
fn the_small_findings_of_a_merged_request_become_one_row() -> Outcome {
    let desk = desk("")?;
    desk.orders()?;
    desk.leaves(vec![
        finding(Severity::Low, "src/gate.rs:3"),
        finding(Severity::Low, "src/lock.rs:9"),
    ])?;
    assert_eq!(desk.left_over()?, None);
    assert_eq!(desk.file("plan.md"), PLAN);

    desk.merges()?;
    assert_eq!(desk.left_over()?.as_deref(), Some("Left21"));
    let line = desk.row_line("Left21");
    for part in [
        "small findings",
        "(1) the text of src/gate.rs:3 is wrong. At `src/gate.rs:3`",
        "(2) the text of src/lock.rs:9 is wrong. At `src/lock.rs:9`",
        "| dev-9 |",
        ": src/gate.rs, src/lock.rs |",
        "| open | 1 | none |",
    ] {
        assert!(line.contains(part), "no {part:?} in {line}");
    }
    assert_eq!(desk.order()?, ["B", "Left21"]);
    let plan = desk.file("plan.md");
    assert_eq!(desk.left_over()?, None);
    assert_eq!(desk.file("plan.md"), plan);
    Ok(())
}

/// Breaks, each in turn: leave out a finding that a person merged over; name it like a small one, or for anybody; or leave
/// the row behind the task's others.
#[test]
fn what_a_person_merged_over_becomes_one_row_before_the_others() -> Outcome {
    let desk = desk("")?;
    desk.orders()?;
    desk.leaves(vec![
        finding(Severity::Low, "src/gate.rs:3"),
        finding(Severity::Medium, "src/wall.rs:1"),
        finding(Severity::High, "src/lock.rs:9"),
    ])?;
    desk.merges()?;
    assert_eq!(desk.left_over()?.as_deref(), Some("Left21"));
    let line = desk.row_line("Left21");
    for part in [
        &format!("findings on {ONE} left open at a merge by hand."),
        "(1) high: the text of src/lock.rs:9 is wrong.",
        "(2) medium: the text of src/wall.rs:1 is wrong.",
        "(3) the text of src/gate.rs:3 is wrong.",
        "| dev-9 |",
    ] {
        assert!(line.contains(part), "no {part:?} in {line}");
    }
    assert_eq!(desk.order()?, ["Left21", "B"]);
    assert_eq!(desk.left_over()?, None);
    Ok(())
}

/// Breaks: leave out what the reviews of a request found that went into the merged one; or write it once more for itself.
#[test]
fn the_findings_of_a_request_that_went_into_another_go_with_it() -> Outcome {
    let desk = desk("")?;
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
    assert_eq!(task.left_open(), [ChangeName::from(pull(ONE))]);
    assert_eq!(desk.left_over()?.as_deref(), Some("Left21"));
    let line = desk.row_line("Left21");
    assert!(
        line.contains("`src/gate.rs:3`") && line.contains("`src/lock.rs:9`"),
        "{line}"
    );
    assert!(desk.store().load(&desk.task)?.left_open().is_empty());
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
fn the_row_of_small_findings_builds_no_feature() -> Outcome {
    let desk = desk("")?;
    let plan = PLAN.replace("| done | 1 | none |", "| done | 1 | Gate |");
    assert_ne!(plan, PLAN);
    fs::write(desk.path("plan.md"), plan)?;
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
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
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
    desk.merges()?;
    assert_eq!(desk.left_over()?.as_deref(), Some("Left21"));
    let late = |line: usize| finding(Severity::Low, &format!("src/lock.rs:{line}"));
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

/// Three merges leave findings in one file. Breaks: write a row for each; leave one out that says something else of a line that the
/// row names; say twice what two of them say alike, or leave a number out for it; put one of another file, or a grave one, into the row; or leave it at the
/// points of one.
#[test]
fn small_findings_on_one_file_go_into_one_row() -> Outcome {
    let desk = desk("")?;
    let gate = || finding(Severity::Low, "src/gate.rs:3");
    let other = |text: &str| Tags {
        text: text.to_owned(),
        ..gate()
    };
    assert_eq!(
        desk.merges_with(ONE, "peer", vec![gate()])?.as_deref(),
        Some("Left21")
    );
    let second = desk.merges_with(
        pr!(22),
        "team-lead",
        vec![
            gate(),
            other("a | b"),
            finding(Severity::Low, "src/lock.rs:9"),
        ],
    )?;
    assert_eq!(second.as_deref(), Some("Left21, Left22"));
    let line = desk.row_line("Left21");
    assert!(line.contains("| open | 1 | none |"), "two findings: {line}");
    let third = desk.merges_with(
        pr!(23),
        "peer",
        vec![
            other("it leaks."),
            other("it waits."),
            finding(Severity::Medium, "src/gate.rs:3"),
        ],
    )?;
    assert_eq!(third.as_deref(), Some("Left21, Left23"));

    let line = desk.row_line("Left21");
    let same = "the text of src/gate.rs:3 is wrong. At `src/gate.rs:3`, found by ";
    assert_eq!(line.matches(same).count(), 1, "{line}");
    for part in [
        &format!("{same}dry-team-lead and dry-peer."),
        &format!("From {}: ", pr!(22)),
        "(2) a \\| b At `src/gate.rs:3`, found by dry-team-lead.",
        &format!("From {}: ", pr!(23)),
        "(3) it leaks. At `src/gate.rs:3`, found by dry-peer.",
        "(4) it waits.",
        "| open | 2 | none |",
    ] {
        assert!(line.contains(part), "no {part:?} in {line}");
    }
    assert!(!line.contains("src/lock.rs"), "{line}");
    assert!(desk.store().load(&desk.task)?.left_open().is_empty());
    let plan = desk.file("plan.md");
    for url in [ONE, pr!(22), pr!(23)] {
        assert_eq!(desk.left_over_of(url)?, None, "{url}");
    }
    assert_eq!(desk.file("plan.md"), plan);
    Ok(())
}

/// Breaks: put a finding into a row whose request is under review, where no reviewer read it; or into one that is over.
#[test]
fn a_row_under_review_or_over_takes_no_finding() -> Outcome {
    for is_over in [false, true] {
        let desk = desk("")?;
        let gate = || vec![finding(Severity::Low, "src/gate.rs:3")];
        desk.merges_with(ONE, "peer", gate())?;
        match is_over {
            true => desk.row_done("Left21")?,
            false => desk.requests(pr!(30), "Left21")?,
        }
        let took = desk.merges_with(pr!(22), "peer", gate())?;
        assert_eq!(took.as_deref(), Some("Left22"), "over: {is_over}");
    }
    Ok(())
}

/// Break: put a finding of the row's own request into that row, which this merge ends, so nobody mends it.
#[test]
fn a_row_that_its_own_merge_ends_takes_no_finding() -> Outcome {
    let desk = desk("")?;
    let gate = || vec![finding(Severity::Low, "src/gate.rs:3")];
    desk.merges_with(ONE, "peer", gate())?;
    let own = pr!(22);
    let took = desk.merges_for((own, "Left21"), "peer", gate())?;
    assert_eq!(took.as_deref(), Some("Left22"));

    let merged = BTreeSet::from([ChangeName::from(pull(own))]);
    desk.co("manager")
        .end_merged(desk.id(), "Left21", &merged)?;
    let line = desk.row_line("Left21");
    assert!(line.contains("| done |"), "{line}");
    let line = desk.row_line("Left22");
    assert!(line.contains("| open |"), "{line}");
    assert!(line.contains("src/gate.rs:3"), "{line}");
    Ok(())
}

/// Break: put a small finding into the row of what a person merged over.
#[test]
fn a_row_of_a_grave_finding_takes_no_small_one() -> Outcome {
    let desk = desk("")?;
    let gate = |severity| vec![finding(severity, "src/gate.rs:3")];
    desk.merges_with(ONE, "peer", gate(Severity::Medium))?;
    let took = desk.merges_with(pr!(22), "peer", gate(Severity::Low))?;
    assert_eq!(took.as_deref(), Some("Left22"));
    Ok(())
}

/// Break: name the member who linked the request as the owner.
#[test]
fn the_row_of_an_outside_author_s_request_is_for_any_developer() -> Outcome {
    let desk = desk("somebody")?;
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
    desk.merges()?;
    desk.left_over()?;
    let line = desk.row_line("Left21");
    assert!(line.contains("| free (developer) |"), "{line}");
    Ok(())
}

/// Breaks, each in turn: write the row in the manager's name; close the task before the row is there; or close it over the
/// row.
#[test]
fn a_task_closes_once_the_rows_of_its_small_findings_are_over() -> Outcome {
    let desk = desk("")?;
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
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

/// Break: close a task whose work is done by itself before the row of its small findings is there, or over that row.
#[test]
fn a_task_that_closes_by_itself_waits_for_its_small_findings() -> Outcome {
    let desk = desk("")?;
    desk.row_done("B")?;
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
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

/// Break: keep a stopped task open for its small findings.
#[test]
fn a_task_stops_over_its_small_findings() -> Outcome {
    let desk = desk("")?;
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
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
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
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
