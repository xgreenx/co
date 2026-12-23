//! The manager places a task on an orbit, and a refusal writes nothing.

use co_core::{Orbit, StepTaken};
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
    assert_eq!(desk.store().load(&desk.task)?.place(), None);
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
