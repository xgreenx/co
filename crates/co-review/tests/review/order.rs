//! The manager puts a task or a row of its plan first or last, and a refusal writes nothing.

use std::{
    fs,
    path::Path,
    thread,
};

use co_core::{
    StepTaken,
    TaskId,
};
use co_review::{
    order::Sequence,
    plan::HandFile,
};
use co_store::{
    order::{
        Base,
        End,
        Subtask,
    },
    task::Tasks,
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
};

/// What an order goes by.
trait Keys {
    /// The keys of an order, each with ` new` where no list names it.
    fn keys(&self) -> Vec<String>;
}

impl Keys for Sequence {
    fn keys(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|(key, by, _)| format!("{key}{by}"))
            .collect()
    }
}

/// Breaks: put a task at the other end; or name a new task when another goes first.
#[test]
fn a_task_goes_first_or_last_and_a_new_one_stays_new() -> Outcome {
    let desk = Desk::open()?;
    let second = desk.open_task("Another")?;
    let board = || desk.co("manager").board_order().map(|order| order.keys());
    let (first, second) = (desk.id().clone(), second.parse::<TaskId>()?);
    desk.co("manager").place(&second, End::First)?;
    assert_eq!(board()?, [second.to_string(), first.to_string()]);
    let third = desk.open_task("One more")?;
    desk.co("manager").place(&first, End::First)?;
    assert_eq!(
        board()?,
        [
            first.to_string(),
            second.to_string(),
            format!("{third} new")
        ]
    );
    desk.co("manager").place(&first, End::Last)?;
    assert_eq!(board()?, [second.to_string(), third, first.to_string()]);
    Ok(())
}

/// Break: drop the check of who asks.
#[test]
fn a_member_who_is_no_manager_places_nothing() -> Outcome {
    let desk = Desk::open()?;
    let refused = desk.co("developer").place(desk.id(), End::First).refused();
    assert_eq!(refused, "the manager orders the work");
    assert_eq!(desk.co("manager").board_order()?.base, Base::default());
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
    let refused = desk.co("manager").place(desk.id(), End::First).refused();
    assert_eq!(
        refused,
        format!("{} is closed; only an open task has an order", desk.task)
    );
    assert_eq!(desk.co("manager").board_order()?.base, Base::default());
    Ok(())
}

/// A plan with an open row `Menu` and `more` under it.
fn menu(more: &str) -> String {
    format!(
        "| row | owner | state |\n|---|---|---|\n| Menu. draw it | free (developer) | open |\n{more}"
    )
}

/// Breaks: drop the check of who asks; or take a closed row, or a name of none, for an open one.
#[test]
fn the_manager_alone_places_an_open_row() -> Outcome {
    let desk = Desk::open()?;
    let plan = menu("| Oven. bake | free (developer) | done |\n");
    fs::write(desk.path("plan.md"), &plan)?;
    let place =
        |key: &str, row: &str| desk.co(key).place_row(&desk.menu_row(row), End::Last);

    assert_eq!(
        place("team-lead", "Menu").refused(),
        "the manager orders the work"
    );
    for row in ["Oven", "Till"] {
        let refused = place("manager", row).refused();
        assert_eq!(refused, format!("{}/{row} is no open row", desk.task));
    }
    assert_eq!(
        desk.co("manager").row_order(desk.id())?.base,
        Base::default()
    );

    place("manager", "Menu")?;
    assert_eq!(
        desk.co("manager").row_order(desk.id())?.keys(),
        [format!("{}/Menu", desk.task)]
    );
    Ok(())
}

impl Desk {
    /// The row `row` of the desk's task.
    fn menu_row(&self, row: &str) -> Subtask {
        Subtask {
            task: self.id().clone(),
            row: row.to_owned(),
        }
    }
}

/// A lead writes the plan while the manager moves a row: each write waits for the other, and neither is lost. Break:
/// read the log before the store's lock in [`co_review::company::Company::place_row`] and write it back whole.
#[test]
fn a_move_and_an_edit_of_the_plan_at_once_both_stand() -> Outcome {
    const TIMES: usize = 20;
    let desk = Desk::open()?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Plan, &menu(""), None))?;
    let edits = |root: &Path, task: &str| {
        let desk = Desk::beside(root, task).expect("a desk");
        (0..TIMES).try_for_each(|n| {
            let text = menu(&format!("| Edit{n}. more | free (developer) | open |\n"));
            let planned =
                desk.co("team-lead")
                    .plan(&desk.rewrite(HandFile::Plan, &text, None));
            planned.map(drop).map_err(|error| error.to_string())
        })
    };
    let moves = || {
        (0..TIMES).try_for_each(|n| {
            let to = if n % 2 == 0 { End::First } else { End::Last };
            let moved = desk.co("manager").place_row(&desk.menu_row("Menu"), to);
            moved.map_err(|error| error.to_string())
        })
    };
    let (root, id) = (desk.store().root(), desk.task.as_str());
    let (edited, moved) = thread::scope(|scope| {
        let edited = scope.spawn(move || edits(root, id));
        let moved = moves();
        (edited.join().expect("the edits ran"), moved)
    });
    assert_eq!((edited, moved), (Ok(()), Ok(())));
    let written = desk.store().text_at("order/events.jsonl")?;
    assert_eq!(written.lines().count(), TIMES);
    assert!(
        desk.file("plan.md")
            .contains(&format!("Edit{}. more", TIMES - 1))
    );
    Ok(())
}
