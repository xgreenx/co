//! Where each move places a task, and the list's order from it.

use std::error::Error;

use co_core::{Body, Created, Event, Moved, Orbit, StepTaken};
use co_store::task::{Place, Task};

/// A task whose log holds its creation at 10:00 and then `bodies`, each at its time of the same day.
fn task(id: &str, bodies: &[(&str, Body)]) -> Result<Task, Box<dyn Error>> {
    let created = Created {
        title: id.into(),
        repos: Vec::new(),
    };
    let mut events = Vec::new();
    for (time, body) in [("10:00:00", created.into())].iter().chain(bodies) {
        events.push(Event {
            at: format!("2026-12-17T{time}+00:00").parse()?,
            session: "local_manager".into(),
            body: body.clone(),
        });
    }
    Ok(Task::fold(id, events)?)
}

fn to(orbit: Orbit) -> Body {
    Moved { to: orbit, word: None }.into()
}

fn step(name: &str) -> Body {
    StepTaken {
        step: name.into(),
        note: "stopped: test".into(),
    }
    .into()
}

/// The list goes by orbit, on each the longest placed first and two placed at once by id; the tasks nobody placed
/// follow, and the closed ones end it. Break: compare the ids before the places, or read a closed task's place.
#[test]
fn the_list_goes_by_orbit_and_a_moved_task_goes_last_on_its_own() -> Result<(), Box<dyn Error>> {
    let mut tasks = [
        task("T-0001", &[("10:01:00", to(Orbit::Now)), ("10:02:00", step("done"))])?,
        task("T-0002", &[])?,
        task("T-0003", &[("10:01:00", to(Orbit::Now)), ("10:04:00", to(Orbit::Now))])?,
        task("T-0004", &[("10:03:00", to(Orbit::Now))])?,
        task("T-0005", &[("10:01:00", to(Orbit::Later))])?,
        task("T-0007", &[("10:05:00", to(Orbit::Next))])?,
        task("T-0006", &[("10:05:00", to(Orbit::Next))])?,
    ];
    tasks.sort_by(Task::by_orbit);
    let ids: Vec<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
    assert_eq!(
        ids,
        ["T-0004", "T-0003", "T-0006", "T-0007", "T-0005", "T-0002", "T-0001"]
    );
    Ok(())
}

/// The later line of a log wins, in one second too, and a closed task has no place. Break: keep the first move.
#[test]
fn a_task_stands_where_its_last_move_placed_it() -> Result<(), Box<dyn Error>> {
    let moves = [("10:01:00", to(Orbit::Later)), ("10:01:00", to(Orbit::Now))];
    let now = Place {
        orbit: Orbit::Now,
        since: "2026-12-17T10:01:00+00:00".parse()?,
    };
    assert_eq!(task("T-0001", &moves)?.place(), Some(now));
    let [first, last] = moves;
    let closed = task("T-0001", &[first, last, ("10:02:00", step("done"))])?;
    assert_eq!(closed.place(), None);
    Ok(())
}
