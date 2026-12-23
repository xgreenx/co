//! The leads hear once that a member has no row left to start: at the pull request for its last one, or at the end of a
//! row that had none.

use std::fs;

use co_core::{PrLinked, PrSettled, PrState};
use co_fixtures::pr;
use co_review::last_row::LastRow;

use crate::fixture::{Desk, Outcome};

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
    /// The plan of `rows`, each its id, owner cell, the rows beside it and state.
    fn plan(&self, rows: &[(&str, &str, &str, &str)]) -> Outcome {
        let mut text =
            "| task | owner | files it owns | runs in parallel with | state |\n|---|---|---|---|---|\n".to_owned();
        for (id, owner, beside, state) in rows {
            text += &format!("| {id}. work | {owner} | docs/flow.md | {beside} | {state} |\n");
        }
        Ok(fs::write(self.path("plan.md"), text)?)
    }

    fn linked(&self, url: &str) -> Outcome {
        self.write_as(
            "dev-row",
            PrLinked {
                url: url.into(),
                author: String::new(),
            },
        )
    }

    /// What the leads hear of dev-row after a write closed its rows `ended`, or after a link for none.
    fn heard(&self, ended: &[&str]) -> Outcome<Option<LastRow>> {
        let ended: Vec<String> = ended.iter().map(|row| (*row).to_owned()).collect();
        Ok(self.co("dev-row").last_row(&self.task, DEV, &ended)?)
    }
}

/// Break: drop the record, and the leads hear it at every link and again at the row's end; read it by the member alone,
/// and nobody hears of its next row.
#[test]
fn the_leads_hear_of_the_last_row_at_its_pull_request_and_once() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("F", "free (developer)", "any", "open"),
    ])?;
    desk.linked(ONE)?;
    let said = desk.heard(&[])?.map(|last| last.to_string());
    let line = format!(
        "dev-row owns 1 open row and has 1 open pull request; no other row waits for them. Free rows that fit: {} F.",
        desk.task
    );
    assert_eq!(said, Some(line));
    assert_eq!(desk.heard(&[])?, None, "a second link");
    desk.plan(&[("A", "dev-row", "any", "done")])?;
    assert_eq!(desk.heard(&["A"])?, None, "its end");
    desk.plan(&[("B", "dev-row", "any", "open")])?;
    assert!(desk.heard(&[])?.is_some(), "the next row");
    Ok(())
}

/// Break: count no pull request, a settled one, or a row another member owns too, and the count is off by one.
#[test]
fn a_row_with_no_open_pull_request_is_left_to_start() -> Outcome {
    let desk = desk()?;
    let shared = ("C", "dev-row, dev-two", "any", "open");
    desk.plan(&[("A", "dev-row", "any", "open"), ("B", "dev-row", "any", "open"), shared])?;
    desk.linked(ONE)?;
    assert_eq!(desk.heard(&[])?, None, "B has none");
    desk.write_as(
        "manager",
        PrSettled {
            url: ONE.into(),
            state: PrState::Merged,
        },
    )?;
    desk.linked(TWO)?;
    assert_eq!(desk.heard(&[])?, None, "one is merged");
    desk.plan(&[("B", "dev-row", "any", "open"), shared])?;
    let last = desk.heard(&[])?.ok_or("nobody heard")?;
    assert_eq!((last.rows, last.prs), (1, 1));
    Ok(())
}

/// Break: count a waiting row as one to start, and the leads hear nothing; leave its name out, and they do not know
/// what holds it.
#[test]
fn a_row_that_waits_for_an_open_row_is_named_and_not_counted() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-row", "any", "open"), ("B", "dev-row", "after A", "open")])?;
    desk.linked(ONE)?;
    let last = desk.heard(&[])?.ok_or("nobody heard")?.to_string();
    assert_eq!(
        last,
        "dev-row owns 2 open rows and has 1 open pull request; `B` waits for `A`. Free rows that fit: none."
    );
    Ok(())
}

/// Break: speak at a link alone, and a row that ends with no pull request leaves its owner idle unheard.
#[test]
fn the_end_of_a_row_without_a_pull_request_is_heard() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-row", "any", "done"), ("B", "dev-row", "any", "open")])?;
    assert_eq!(desk.heard(&["A"])?, None, "B is left");
    desk.plan(&[("A", "dev-row", "any", "done"), ("B", "dev-row", "any", "done")])?;
    let last = desk.heard(&["B"])?.ok_or("nobody heard")?.to_string();
    assert_eq!(last, "dev-row owns no open row. Free rows that fit: none.");
    Ok(())
}

/// Break: ask for no row of the task's own, and a pull request beside every plan is heard as a last row.
#[test]
fn a_pull_request_of_a_member_with_no_row_there_is_not_heard() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-two", "any", "open")])?;
    desk.linked(ONE)?;
    assert_eq!(desk.heard(&[])?, None);
    Ok(())
}
