//! The row for what a merged request left open: what stands in it, and that no finding stands in two.

use std::fs;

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
use co_store::task::{
    Step,
    Tasks as _,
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

    /// The row that [`ONE`]'s open findings became just now.
    fn left_over(&self) -> Outcome<Option<String>> {
        let change = ChangeName::from(pull(ONE));
        Ok(self.co("manager").leave_over(self.id(), &change)?)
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

/// Breaks, each in turn: write the row before the merge; put a finding of another severity into it; or write no line that
/// names the findings, and the second pass makes a second row.
#[test]
fn the_small_findings_of_a_merged_request_become_one_row() -> Outcome {
    let desk = desk("")?;
    desk.leaves(vec![
        finding(Severity::Low, "src/gate.rs:3"),
        finding(Severity::Medium, "src/wall.rs:1"),
        finding(Severity::Low, "src/lock.rs:9"),
    ])?;
    assert_eq!(desk.left_over()?, None);
    assert_eq!(desk.file("plan.md"), PLAN);

    desk.merges()?;
    assert_eq!(desk.left_over()?.as_deref(), Some("Small21"));
    let line = desk.row_line("Small21");
    for part in [
        "(1) the text of src/gate.rs:3 is wrong. At `src/gate.rs:3`",
        "(2) the text of src/lock.rs:9 is wrong. At `src/lock.rs:9`",
        "| dev-9 |",
        ": src/gate.rs, src/lock.rs |",
        "| open | 1 | none |",
    ] {
        assert!(line.contains(part), "no {part:?} in {line}");
    }
    assert!(!line.contains("src/wall.rs"), "{line}");
    let plan = desk.file("plan.md");
    assert_eq!(desk.left_over()?, None);
    assert_eq!(desk.file("plan.md"), plan);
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
    assert_eq!(desk.left_over()?.as_deref(), Some("Small21"));
    let line = desk.row_line("Small21");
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
    assert_eq!(desk.left_over()?.as_deref(), Some("Small21"));
    let late = |line: usize| finding(Severity::Low, &format!("src/lock.rs:{line}"));
    let left = Verdict {
        findings: (1..=4).map(late).collect(),
        ..approve(ONE, "team-lead", &["team-lead"])
    };
    desk.write_as("team-lead", left)?;
    assert_eq!(desk.left_over()?.as_deref(), Some("Small21n2"));
    let line = desk.row_line("Small21n2");
    assert!(line.contains("| open | 2 | none |"), "{line}");
    assert!(!line.contains("src/gate.rs"), "{line}");
    Ok(())
}

/// Break: name the member who linked the request as the owner.
#[test]
fn the_row_of_an_outside_author_s_request_is_for_any_developer() -> Outcome {
    let desk = desk("somebody")?;
    desk.leaves(vec![finding(Severity::Low, "src/gate.rs:3")])?;
    desk.merges()?;
    desk.left_over()?;
    let line = desk.row_line("Small21");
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
        refused.contains(&format!("the reviews of {ONE} left small findings")),
        "{refused}"
    );
    assert_eq!(desk.file("plan.md"), plan);

    desk.left_over()?;
    let refused = closes().refused();
    assert!(refused.contains("rows of its plan: Small21."), "{refused}");
    desk.row_done("Small21")?;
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
    assert_eq!(desk.left_over()?.as_deref(), Some("Small21"));
    assert_eq!(step()?, Step::Learning);
    desk.row_done("Small21")?;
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
    let its: Vec<&str> = steps
        .lines()
        .filter(|one| one.contains("Small21"))
        .collect();
    assert!(
        matches!(its[..], [one] if one.contains("live: what each finding named")),
        "{steps}"
    );
    Ok(())
}
