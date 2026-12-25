//! The manager places a task or a row of its plan on an orbit, and a refusal writes nothing.

use std::path::Path;
use std::thread;

use co_core::{Orbit, StepTaken};
use co_review::plan::HandFile;
use co_store::task::Tasks;

use crate::fixture::{Desk, Outcome, Refused};

/// Break: write another orbit than the one named.
#[test]
fn the_manager_places_a_task() -> Outcome {
    let desk = Desk::open()?;
    for to in [Orbit::Next, Orbit::Now] {
        desk.co("manager").place(&desk.task, to)?;
        let place = desk.store().load(&desk.task)?.place();
        assert_eq!(place.map(|place| place.orbit), Some(to));
    }
    Ok(())
}

/// Break: drop the check of who asks.
#[test]
fn a_member_who_is_no_manager_places_nothing() -> Outcome {
    let desk = Desk::open()?;
    let refused = desk.co("developer").place(&desk.task, Orbit::Now).refused();
    assert_eq!(refused, "the manager places the tasks");
    assert_eq!(desk.store().load(&desk.task)?.moved, None);
    Ok(())
}

/// Break: drop the check that the task is open.
#[test]
fn a_closed_task_is_not_placed() -> Outcome {
    let desk = Desk::open()?;
    // A manager of an open task, since the other closes.
    desk.open_task("Another")?;
    let done = StepTaken {
        step: "done".into(),
        note: "stopped: test".into(),
    };
    desk.write_as("manager", done)?;
    let refused = desk.co("manager").place(&desk.task, Orbit::Now).refused();
    assert_eq!(
        refused,
        format!("{} is closed; only an open task has an orbit", desk.task)
    );
    assert_eq!(desk.store().load(&desk.task)?.moved, None);
    Ok(())
}

/// A plan with an open row `Menu` and `more` under it.
fn menu(more: &str) -> String {
    format!("| row | owner | state |\n|---|---|---|\n| Menu. draw it | free (developer) | open |\n{more}")
}

/// Breaks: drop the check of who asks; or take a closed row, or a name of none, for an open one.
#[test]
fn the_manager_alone_places_an_open_row() -> Outcome {
    let desk = Desk::open()?;
    let plan = menu("| Oven. bake | free (developer) | done |\n");
    desk.co("team-lead").plan(&desk.rewrite(HandFile::Plan, &plan, None))?;
    let place = |key: &str, row: &str| desk.co(key).place_row(&desk.task, row, Orbit::Later);

    assert_eq!(place("team-lead", "Menu").refused(), "the manager places the rows");
    for row in ["Oven", "Till"] {
        let refused = place("manager", row).refused();
        assert_eq!(refused, format!("{} has no open row {row}", desk.task));
    }
    assert!(desk.store().load(&desk.task)?.row_places.is_empty());

    let places = place("manager", "Menu")?.row_places;
    assert_eq!(places.get("Menu").map(|place| place.orbit), Some(Orbit::Later));
    Ok(())
}

/// A lead writes the plan while the manager moves a row: each write waits for the other, and neither is lost. Break:
/// read the log before the store's lock in [`co_review::company::Company::place_row`] and write it back whole.
#[test]
fn a_move_and_an_edit_of_the_plan_at_once_both_stand() -> Outcome {
    const TIMES: usize = 20;
    let desk = Desk::open()?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &menu(""), None))?;
    let before = desk.store().load(&desk.task)?.events.len();
    let edits = |root: &Path, task: &str| {
        let desk = Desk::beside(root, task).expect("a desk");
        (0..TIMES).try_for_each(|n| {
            let text = menu(&format!("| Edit{n}. more | free (developer) | open |\n"));
            let planned = desk.co("team-lead").plan(&desk.rewrite(HandFile::Plan, &text, None));
            planned.map(drop).map_err(|error| error.to_string())
        })
    };
    let moves = || {
        (0..TIMES).try_for_each(|n| {
            let to = if n % 2 == 0 { Orbit::Now } else { Orbit::Later };
            let moved = desk.co("manager").place_row(&desk.task, "Menu", to);
            moved.map(drop).map_err(|error| error.to_string())
        })
    };
    let (root, id) = (desk.store().root(), desk.task.as_str());
    let (edited, moved) = thread::scope(|scope| {
        let edited = scope.spawn(move || edits(root, id));
        let moved = moves();
        (edited.join().expect("the edits ran"), moved)
    });
    assert_eq!((edited, moved), (Ok(()), Ok(())));
    let task = desk.store().load(&desk.task)?;
    let moves = task.events.iter().skip(before);
    let moves = moves.filter(|event| matches!(event.body, co_core::Body::RowMoved(_)));
    assert_eq!(moves.count(), TIMES);
    assert!(desk.file("plan.md").contains(&format!("Edit{}. more", TIMES - 1)));
    Ok(())
}
