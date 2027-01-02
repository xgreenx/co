//! A member has no row left to start, told once: at the pull request for its last one, or at the end of a row that had
//! none.

use std::fs;

use co_core::{
    PrLinked,
    PrSettled,
    PrState,
    PrTagged,
    ScopePlaces,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_review::{
    at_rest::Moves,
    plan::{
        Ended,
        Question,
    },
};
use co_store::raised::TaskQuestions;

use crate::fixture::{
    Desk,
    Outcome,
};

/// The member the cases follow.
const DEV: &str = "local_dev-row";

/// Its first pull request and its second.
const ONE: &str = pr!(21);
const TWO: &str = pr!(22);

/// A desk with dev-row and dev-two on the staff.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    for key in ["dev-row", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    Ok(desk)
}

impl Desk {
    /// The plan of `rows`, each its id, owner cell, the rows it waits for and state.
    pub(crate) fn plan(&self, rows: &[(&str, &str, &str, &str)]) -> Outcome {
        self.plan_of(&self.task, rows)
    }

    /// The plan of `task` with `rows`, as [`Desk::plan`] writes it.
    pub(crate) fn plan_of(
        &self,
        task: &str,
        rows: &[(&str, &str, &str, &str)],
    ) -> Outcome {
        let mut text =
            "| task | owner | files it owns | after | state | points |\n|---|---|---|---|---|---|\n".to_owned();
        for (id, owner, after, state) in rows {
            text += &format!(
                "| {id}. work | {owner} | docs/flow.md | {after} | {state} | 1 |\n"
            );
        }
        Ok(fs::write(
            self.store().root().join(task).join("plan.md"),
            text,
        )?)
    }

    fn linked(&self, url: &str) -> Outcome {
        self.linked_to(&self.task, url)
    }

    /// `url` linked to `task` by dev-row.
    pub(crate) fn linked_to(&self, task: &str, url: &str) -> Outcome {
        self.write_to(
            task,
            "dev-row",
            PrLinked {
                url: pull(url).into(),
                author: String::new(),
            },
        )
    }

    /// Whether dev-row has no row left to start, for the first time with these rows: after a write closed its rows
    /// `ended`, or after a link for none.
    fn heard(&self, ended: &[&str]) -> Outcome<bool> {
        match ended {
            [] => Ok(self.co("dev-row").last_row(&self.task.parse()?, DEV)?),
            ended => self.recorded(DEV, ended),
        }
    }

    /// Whether the end of the rows `ended` of `member` records that it has none left to start.
    fn recorded(&self, member: &str, ended: &[&str]) -> Outcome<bool> {
        let ended = Ended {
            member: member.to_owned(),
            rows: ended.iter().map(|row| (*row).to_owned()).collect(),
            question: Question::Note,
        };
        let records = || {
            let log = self.file("events.jsonl");
            log.matches(r#""kind":"last-rows""#).count()
        };
        let before = records();
        self.co("dev-row").after_ended(
            &self.task.parse()?,
            &[ended],
            TaskQuestions::default(),
        )?;
        Ok(records() > before)
    }
}

/// Break: drop the record, and the member hears it at every link and again at the row's end; read it by the member alone,
/// and it hears nothing after its next row.
#[test]
fn the_last_row_is_told_at_its_pull_request_and_once() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("F", "free (developer)", "any", "open"),
    ])?;
    desk.linked(ONE)?;
    assert!(desk.heard(&[])?);
    assert!(!desk.heard(&[])?, "a second link");
    desk.plan(&[("A", "dev-row", "any", "done")])?;
    assert!(!desk.heard(&["A"])?, "its end");
    desk.plan(&[("B", "dev-row", "any", "open")])?;
    assert!(desk.heard(&[])?, "the next row");
    Ok(())
}

/// Break: count no pull request, a settled one, or a row another member owns too, and it is told too early or never.
#[test]
fn a_row_with_no_open_pull_request_is_left_to_start() -> Outcome {
    let desk = desk()?;
    let shared = ("C", "dev-row, dev-two", "any", "open");
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
        shared,
    ])?;
    desk.linked(ONE)?;
    assert!(!desk.heard(&[])?, "B has none");
    desk.write_as(
        "manager",
        PrSettled {
            url: pull(ONE).into(),
            state: PrState::Merged,
        },
    )?;
    desk.linked(TWO)?;
    assert!(!desk.heard(&[])?, "one is merged");
    desk.plan(&[("B", "dev-row", "any", "open"), shared])?;
    assert!(desk.heard(&[])?);
    Ok(())
}

/// Break: count a waiting row as one to start, and nobody is told.
#[test]
fn a_row_that_waits_for_an_open_row_is_none_to_start() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "A", "open"),
    ])?;
    desk.linked(ONE)?;
    assert!(desk.heard(&[])?);
    Ok(())
}

/// Break: read a wait from the owner cell, and a row that only its words call a waiting one is none to start.
#[test]
fn a_wait_in_the_owner_cell_is_none() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row, after A", "any", "open"),
    ])?;
    desk.linked(ONE)?;
    assert!(!desk.heard(&[])?);
    Ok(())
}

/// Break: record it at a link alone, and a row that ends with no pull request leaves no record.
#[test]
fn the_end_of_a_row_without_a_pull_request_is_heard() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "done"),
        ("B", "dev-row", "any", "open"),
    ])?;
    assert!(!desk.heard(&["A"])?, "B is left");
    desk.plan(&[
        ("A", "dev-row", "any", "done"),
        ("B", "dev-row", "any", "done"),
    ])?;
    assert!(desk.heard(&["B"])?);
    Ok(())
}

/// Break: ask for no row of the task's own, and a pull request beside every plan is heard as a last row.
#[test]
fn a_pull_request_of_a_member_with_no_row_there_is_not_heard() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-two", "any", "open")])?;
    desk.linked(ONE)?;
    assert!(!desk.heard(&[])?);
    Ok(())
}

/// Break: take a design that names no row for the work of one.
#[test]
fn a_design_takes_no_row_off() -> Outcome {
    for design in [false, true] {
        let desk = desk()?;
        desk.plan(&[("A", "dev-row", "any", "open")])?;
        desk.linked(ONE)?;
        let seat = PrTagged {
            url: pull(ONE).into(),
            importance: "design:architect".to_owned(),
            groups: vec![vec!["architect".to_owned()]],
            holds: ScopePlaces::default(),
            without: Vec::new(),
        };
        if design {
            desk.write_as("manager", seat)?;
        }
        assert_eq!(desk.heard(&[])?, !design);
    }
    Ok(())
}

/// Break: sum the pull requests over all tasks, and two of one task hide a row of another.
#[test]
fn a_pull_request_takes_a_row_off_in_its_own_task_alone() -> Outcome {
    let desk = desk()?;
    let other = desk.open_task("Another")?;
    desk.plan(&[("A", "dev-row", "any", "open")])?;
    let plan = desk.file("plan.md");
    fs::write(desk.store().root().join(&other).join("plan.md"), plan)?;
    desk.linked(ONE)?;
    desk.linked(TWO)?;
    assert!(!desk.heard(&[])?, "the other task's row has none");
    desk.linked_to(&other, pr!(23))?;
    assert!(desk.heard(&[])?);
    Ok(())
}

/// Break: read the wait from the `after` cell alone, and a held row is one to start; or take a state of no
/// known form for open.
#[test]
fn a_row_whose_state_says_it_waits_is_none_to_start() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "held (P-1)"),
        ("C", "dev-row", "any", "waiting"),
        ("F", "free (developer)", "any", "held (P-2)"),
    ])?;
    assert!(!desk.heard(&[])?, "A has no pull request yet");
    desk.linked(ONE)?;
    assert!(desk.heard(&[])?);
    Ok(())
}

/// Break: take every end for a new state, and a member whose rest was in review before is told of at each end.
#[test]
fn an_end_that_leaves_the_rest_as_it_was_is_not_heard() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "done"),
        ("B", "dev-row", "any", "open"),
    ])?;
    desk.linked(ONE)?;
    desk.linked(TWO)?;
    assert!(!desk.heard(&["A"])?);
    Ok(())
}

/// Break: read the record without its member, and a second member with a row of the same id is never heard of.
#[test]
fn the_record_of_one_member_silences_no_other() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-row", "any", "done")])?;
    assert!(desk.heard(&["A"])?);
    assert!(desk.recorded("local_dev-two", &["A"])?);
    Ok(())
}

/// Break: compare the rows for equality, and the end of one of two rows heard of is heard again.
#[test]
fn the_end_of_one_of_the_rows_heard_of_is_not_heard_again() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
    ])?;
    desk.linked(ONE)?;
    desk.linked(TWO)?;
    assert!(desk.heard(&[])?);
    for url in [ONE, TWO] {
        desk.write_as(
            "manager",
            PrSettled {
                url: pull(url).into(),
                state: PrState::Merged,
            },
        )?;
    }
    desk.plan(&[
        ("A", "dev-row", "any", "done"),
        ("B", "dev-row", "any", "done"),
    ])?;
    assert!(!desk.heard(&["B"])?);
    Ok(())
}

/// Break: offer a free row that waits for an open one.
#[test]
fn a_free_row_that_waits_is_not_named() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("F", "free (developer)", "A", "open"),
    ])?;
    desk.linked(ONE)?;
    assert!(desk.heard(&[])?);
    let roster = desk.store().roster()?;
    let member = roster.by_session(DEV).ok_or("dev-row is on the staff")?;
    let free = desk.co("dev-row").free_rows(member, &Moves::default())?;
    assert!(free.0.is_empty(), "{free}");
    Ok(())
}
