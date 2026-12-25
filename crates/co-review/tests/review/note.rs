//! `co tell`: a member's note to the owner.

use std::fs;

use co_core::attached::Attached;
use co_core::{Refusal, StepTaken};
use co_messages::question::About;
use co_store::task::{Step, Tasks as _};

use crate::fixture::{Desk, Outcome, Refused as _};

/// What a note without files stores.
fn bare() -> Result<Vec<Attached>, Refusal> {
    Ok(Vec::new())
}

fn about(text: &str) -> About {
    text.parse().expect("a task or a row")
}

/// What a note that is refused stores.
fn unasked() -> Result<Vec<Attached>, Refusal> {
    panic!("a file is stored for a note that is refused")
}

/// Breaks: say of the first note of a day that it is the second, or count another member's.
#[test]
fn a_note_stands_in_the_log_and_the_second_of_a_day_is_told_so() -> Outcome {
    let desk = Desk::open()?;
    assert!(
        !desk
            .co("developer")
            .tell_owner(&about(&desk.task), "The oven is in.".into(), bare)?
    );
    assert!(
        !desk
            .co("team-lead")
            .tell_owner(&about(&desk.task), "It heats.".into(), bare)?
    );
    assert!(
        desk.co("developer")
            .tell_owner(&about(&desk.task), "It bakes.".into(), bare)?
    );
    let task = desk.store().load(&desk.task)?;
    let notes: Vec<(&str, &str)> = task.notes().map(|note| (note.by, note.told.text.as_str())).collect();
    let expected = [
        ("local_developer", "The oven is in."),
        ("local_team-lead", "It heats."),
        ("local_developer", "It bakes."),
    ];
    assert_eq!(notes, expected);
    Ok(())
}

/// Breaks: take a stranger's note, an empty one, or one that holds a credential; or store its files before that.
#[test]
fn what_is_no_note_is_written_nowhere() -> Outcome {
    let desk = Desk::open()?;
    desk.co("nobody")
        .tell_owner(&about(&desk.task), "Hello.".into(), unasked)
        .refused();
    let empty = desk
        .co("developer")
        .tell_owner(&about(&desk.task), " \n".into(), unasked)
        .refused();
    assert!(empty.starts_with("the note is empty"), "{empty}");
    let secret = format!("use AKIA{}", "B".repeat(16));
    let secret = desk
        .co("developer")
        .tell_owner(&about(&desk.task), secret, unasked)
        .refused();
    assert!(secret.contains("a credential"), "{secret}");
    assert!(!secret.contains("AKIA"), "{secret}");
    assert_eq!(desk.store().load(&desk.task)?.notes().count(), 0);
    Ok(())
}

/// Break: drop the check, and a closed task takes a note.
#[test]
fn a_closed_task_takes_no_note() -> Outcome {
    let desk = Desk::open()?;
    let done = StepTaken {
        step: Step::Done.name().into(),
        note: "done".into(),
    };
    desk.write_as("manager", done)?;
    let refusal = desk
        .co("developer")
        .tell_owner(&about(&desk.task), "One more.".into(), unasked)
        .refused();
    assert!(refusal.contains("is closed"), "{refusal}");
    Ok(())
}

/// Breaks: lose the row a note is for, or take one that the plan does not have.
#[test]
fn a_note_for_a_row_keeps_it() -> Outcome {
    let desk = Desk::open()?;
    let plan = "| task | owner | state |\n|---|---|---|\n| Menu | peer | open |\n";
    fs::write(desk.path("plan.md"), plan)?;
    let on = |row: &str| about(&format!("{}/{row}", desk.task));
    desk.co("developer")
        .tell_owner(&on("Menu"), "It is red.".into(), bare)?;
    let none = desk
        .co("developer")
        .tell_owner(&on("Oven"), "It is hot.".into(), unasked)
        .refused();
    assert_eq!(none, format!("the plan of {} has no row Oven", desk.task));
    let task = desk.store().load(&desk.task)?;
    let rows: Vec<Option<&str>> = task.notes().map(|note| note.told.row.as_deref()).collect();
    assert_eq!(rows, [Some("Menu")]);
    Ok(())
}
