//! How a member stands: at a look, at work or free, whether it was put to rest, and what each of its rows waits for.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Doing,
    LookOpened,
    Paused,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_ledger::stages::{
    Stages,
    Standing,
};
use co_review::member_now::MemberNow;
use co_store::{
    Next,
    Stood,
    order::Subtask,
    roster::{
        Change,
        Roster,
    },
};

use crate::fixture::{
    Desk,
    LATER,
    Outcome,
};

/// A desk with dev-row and dev-two on the staff.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    for key in ["dev-row", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    Ok(desk)
}

impl Desk {
    /// How dev-row stands.
    fn dev_row(&self) -> Outcome<MemberNow> {
        let mut now = self.co("manager").each_now(&Roster::of(self.store())?)?;
        Ok(now.remove("local_dev-row").ok_or("no dev-row")?)
    }

    /// The owner stops all work but that of `row`.
    fn stops_all_but(&self, row: &str) -> Outcome {
        self.staff(Change::Held {
            at: "2026-12-17T10:00:00+00:00".parse()?,
            entry: "P-1".to_owned(),
            words: format!("stop all but {row}"),
            except: [format!("{}/{row}", self.id())].into(),
        })
    }

    /// The daemon tells that `next` comes next for `row`.
    fn stands(&self, row: &str, next: Next) -> Outcome<Stages> {
        let stood = Stood {
            next,
            merged: 0,
            requests: 0,
            moved: None,
            waits: false,
        };
        let subtask = Subtask {
            task: self.id().clone(),
            row: row.to_owned(),
        };
        Ok(Stages {
            rows: BTreeMap::from([(subtask, Standing::of(&stood, &[], None, None))]),
            failed: None,
            before: BTreeMap::new(),
            at: Some(LATER.parse()?),
        })
    }
}

/// Break: count a stopped row as work where nobody tells how far it is, and its member hears of no other row.
#[test]
fn a_row_under_the_owners_stop_is_no_work_told_or_not() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("F", "free (developer)", "any", "open"),
    ])?;
    let before = desk.dev_row()?;
    assert_eq!((before.doing(), before.rests()), (Doing::Works, false));
    desk.stops_all_but("F")?;
    let told = desk.stands("A", Next::Lift(Box::new(Next::Write)))?;
    for stages in [None, Some(told)] {
        let known = stages.is_some();
        desk.stages.0.replace(stages);
        let now = desk.dev_row()?;
        assert_eq!((now.doing(), now.rests()), (Doing::Free, true), "{known}");
        assert_eq!(
            now.at_rest().to_string(),
            "You are free: your open piece waits for others (A for the end of the stop).",
            "{known}"
        );
    }
    Ok(())
}

/// Break: take a request without a row off before the stopped rows, and it is counted for the one that is stopped.
#[test]
fn a_request_without_a_row_is_for_a_row_that_goes_on() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
    ])?;
    desk.linked_to(&desk.task, pr!(21))?;
    assert_eq!(desk.dev_row()?.doing(), Doing::Works, "one is left");
    desk.stops_all_but("B")?;
    let now = desk.dev_row()?;
    assert_eq!((now.doing(), now.rests()), (Doing::Free, true));
    assert!(now.has_request());
    Ok(())
}

/// Break: let a row hide the look, and its member hears of a piece before it looked.
#[test]
fn a_look_comes_before_a_row() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "free (developer)", "any", "open"),
        ("B", "dev-row", "any", "open"),
    ])?;
    let opened = LookOpened {
        row: "A".to_owned(),
        requests: BTreeSet::from([pull(pr!(21)).into()]).into(),
    };
    desk.write_as("dev-two", opened)?;
    assert_eq!(desk.dev_row()?.doing(), Doing::Works);
    desk.co("dev-row").take_look(desk.id(), "A")?;
    assert_eq!(desk.dev_row()?.doing(), Doing::Looks);
    Ok(())
}

/// Break: let the rest hide the rows, and who counts the work of a member put to rest finds none.
#[test]
fn a_member_put_to_rest_keeps_its_rows() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-row", "any", "open")])?;
    assert!(desk.dev_row()?.put_to_rest.is_none());
    let now = desk.store().now();
    let rest =
        Roster::of(desk.store())?.put_to_rest("dev-row", "local_lead", "a test", now)?;
    desk.staff(rest)?;
    let stands = desk.dev_row()?;
    assert!(stands.put_to_rest.is_some());
    assert_eq!(stands.doing(), Doing::Works);
    Ok(())
}

/// Break: name the row of a paused task as work to go on with, or count its member among those with nothing open.
#[test]
fn a_row_of_a_paused_task_is_not_in_work_and_keeps_its_member_from_rest() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-row", "any", "open")])?;
    let word = "W-0001".parse()?;
    desk.write_as("manager", Paused { word })?;
    let now = desk.dev_row()?;
    assert_eq!((now.doing(), now.rests()), (Doing::Free, false));
    Ok(())
}

/// Break: count a request of a paused task, and its member counts as busy with work that nobody goes on with.
#[test]
fn a_request_of_a_paused_task_is_none_that_goes_on() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-row", "any", "open")])?;
    desk.linked_to(&desk.task, pr!(21))?;
    assert!(desk.dev_row()?.has_request());
    let word = "W-0001".parse()?;
    desk.write_as("manager", Paused { word })?;
    assert!(!desk.dev_row()?.has_request());
    Ok(())
}
