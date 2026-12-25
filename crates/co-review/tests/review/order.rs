//! `co plans-after`: the manager or a team lead gives every open task's plan the column `after`, in one write or as a
//! trial that writes nothing.

use std::fs;

use co_review::order::Left;
use co_store::{Cell, Given, HandState, Ungiven, Untyped};

use crate::fixture::{Desk, Outcome, Refused};

/// `text` as a cell given by hand.
fn cell(text: &str) -> Cell {
    Cell::try_from(text.to_owned()).expect("one line without a pipe")
}

/// `text` as a state given by hand.
fn stated(text: &str) -> HandState {
    HandState::try_from(text.to_owned()).expect("open or held")
}

/// A plan whose table has no `after`.
const BEFORE: &str =
    "# plan\n\n| task | owner | state |\n|---|---|---|\n| Core | dev-1 | open |\n| Mark | dev-1 | waiting |\n";

/// A trial prints the diff and writes nothing; a write gives the plan its column, with the cells its lead gave. Break:
/// write in a trial, or take a row's own cells over those given.
#[test]
fn a_trial_writes_nothing_and_a_write_gives_each_open_plan_after() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("manager", "manager", "claude")?;
    fs::write(desk.path("plan.md"), BEFORE)?;
    let given = [Given {
        task: desk.id().to_string(),
        row: "Mark".to_owned(),
        after: Some(cell("Core")),
        state: Some(stated("open")),
    }];
    let trial = desk.co("manager").order(&given, false)?;
    assert_eq!(trial.ordered.len(), 1);
    assert_eq!(desk.file("plan.md"), BEFORE);
    let written = desk.co("manager").order(&given, true)?;
    assert_eq!(written.ordered[0].planned.diff(), trial.ordered[0].planned.diff());
    let plan = desk.file("plan.md");
    assert!(
        plan.contains("| task | owner | after | points | feature | state |"),
        "{plan}"
    );
    assert!(plan.contains("| Mark | dev-1 | Core |  |  | open |"), "{plan}");
    assert!(desk.co("manager").order(&[], true)?.ordered.is_empty());
    Ok(())
}

/// A row given by hand that its plan lacks, or that an open task does not hold, leaves that plan as it is and is
/// named. Break: write the plan without the given row.
#[test]
fn a_given_row_the_plan_lacks_leaves_the_plan_and_is_named() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("manager", "manager", "claude")?;
    fs::write(desk.path("plan.md"), BEFORE)?;
    let given = |task: &str, row: &str| Given {
        task: task.to_owned(),
        row: row.to_owned(),
        after: None,
        state: Some(stated("open")),
    };
    let rows = [
        given(desk.id().as_str(), "Gone"),
        given("a task no longer open", "Mark"),
    ];
    let orders = desk.co("manager").order(&rows, true)?;
    assert!(orders.ordered.is_empty());
    let named = |task: &str, row: &str| Ungiven::Unopen {
        task: task.to_owned(),
        row: row.to_owned(),
    };
    assert_eq!(
        orders.left,
        [
            Left::from(named(desk.id().as_str(), "Gone")),
            Left::from(named("a task no longer open", "Mark"))
        ]
    );
    assert_eq!(desk.file("plan.md"), BEFORE);
    Ok(())
}

/// A given `after` that names no row leaves the plan as it is and is named, as a hand write of it is refused. Break:
/// write a plan that `typed` refuses.
#[test]
fn a_given_after_naming_no_row_leaves_the_plan_and_is_named() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("manager", "manager", "claude")?;
    fs::write(desk.path("plan.md"), BEFORE)?;
    let given = [Given {
        task: desk.id().to_string(),
        row: "Mark".to_owned(),
        after: Some(cell("Gone")),
        state: None,
    }];
    let orders = desk.co("manager").order(&given, true)?;
    assert!(orders.ordered.is_empty());
    let [Left::Typed { task, typed }] = &orders.left[..] else {
        panic!("one plan left for its rows: {:?}", orders.left);
    };
    assert_eq!(task, desk.id().as_str());
    let why: Vec<(&str, &[Untyped])> = typed.iter().map(|row| (row.id.as_str(), &row.why[..])).collect();
    assert_eq!(why, [("Mark", &[Untyped::Unnamed("Gone".to_owned())][..])]);
    assert_eq!(desk.file("plan.md"), BEFORE);
    Ok(())
}

/// The order writes no owner cell: an owner cell nobody is offered, on a row given or not, stood so before and leaves no
/// plan as it is. Break: check every row of the new plan, or keep `Owner` among the faults of a given row.
#[test]
fn only_what_the_given_cells_write_is_checked() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("manager", "manager", "claude")?;
    let before = format!("{BEFORE}| Old | the lead decides | open |\n| Kept | the lead decides | open |\n");
    fs::write(desk.path("plan.md"), &before)?;
    let given = ["Mark", "Kept"].map(|row| Given {
        task: desk.id().to_string(),
        row: row.to_owned(),
        after: Some(cell("Core")),
        state: None,
    });
    let orders = desk.co("manager").order(&given, true)?;
    assert_eq!(orders.left, []);
    let plan = desk.file("plan.md");
    assert!(plan.contains("| Old | the lead decides | any |  |  | open |"), "{plan}");
    assert!(plan.contains("| Mark | dev-1 | Core |  |  | open |"), "{plan}");
    assert!(
        plan.contains("| Kept | the lead decides | Core |  |  | open |"),
        "{plan}"
    );
    Ok(())
}

/// Only the manager and the team leads give every plan its order. Break: let any member run it.
#[test]
fn only_the_manager_or_a_team_lead_orders_the_plans() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("developer", "developer", "claude")?;
    fs::write(desk.path("plan.md"), BEFORE)?;
    assert_eq!(
        desk.co("developer").order(&[], true).refused(),
        "the plans of all open tasks are the manager's and the team leads'; developer is developer."
    );
    assert_eq!(desk.file("plan.md"), BEFORE);
    Ok(())
}
