//! `co tell`: a member's note to the owner.

use co_core::{
    Assigned,
    Late,
    Refusal,
    StepTaken,
    TakeSaid,
    Taken,
    TimePart,
    attached::Attached,
};
use co_store::task::{
    Step,
    Tasks as _,
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
};

/// What a note without files stores.
fn bare() -> Result<Vec<Attached>, Refusal> {
    Ok(Vec::new())
}

/// What a note that is refused stores.
fn unasked() -> Result<Vec<Attached>, Refusal> {
    panic!("a file is stored for a note that is refused")
}

/// Breaks: say of the first note of a day that it is the second, or count another member's.
#[test]
fn a_note_stands_in_the_log_and_the_second_of_a_day_is_told_so() -> Outcome {
    let desk = Desk::open()?;
    assert!(!desk.co("developer").tell_owner(
        &desk.task,
        "The oven is in.".into(),
        None,
        bare
    )?);
    assert!(!desk.co("team-lead").tell_owner(
        &desk.task,
        "It heats.".into(),
        None,
        bare
    )?);
    assert!(desk.co("developer").tell_owner(
        &desk.task,
        "It bakes.".into(),
        None,
        bare
    )?);
    let task = desk.store().load(&desk.task)?;
    let notes: Vec<(&str, &str)> = task
        .notes()
        .map(|note| (note.by, note.told.text.as_str()))
        .collect();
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
        .tell_owner(&desk.task, "Hello.".into(), None, unasked)
        .refused();
    let empty = desk
        .co("developer")
        .tell_owner(&desk.task, " \n".into(), None, unasked)
        .refused();
    assert!(empty.starts_with("the note is empty"), "{empty}");
    let secret = format!("use AKIA{}", "B".repeat(16));
    let secret = desk
        .co("developer")
        .tell_owner(&desk.task, secret, None, unasked)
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
        .tell_owner(&desk.task, "One more.".into(), None, unasked)
        .refused();
    assert!(refusal.contains("is closed"), "{refusal}");
    Ok(())
}

/// An answer about a row's time stands as that row's newest, and is no note of the day; one for a row that nobody took,
/// or by a member who never took it, is refused; the member's new session after it was hired anew answers for it.
/// Breaks: take the answer for the day's second note; write one for a row nobody took; let somebody who never took the
/// row answer for it; or refuse the name's new session.
#[test]
fn an_answer_about_a_row_s_time_stands_at_the_row() -> Outcome {
    let desk = Desk::open()?;
    let late = |part| {
        Some(Late {
            row: "Oven".to_owned(),
            part,
        })
    };
    let refusal = desk
        .co("developer")
        .tell_owner(
            &desk.task,
            "Reviews.".into(),
            late(TimePart::Reviews),
            unasked,
        )
        .refused();
    assert!(
        refusal.contains("no row `Oven` that somebody took"),
        "{refusal}"
    );
    let taken = Taken {
        role: "developer".to_owned(),
        member: "local_developer".to_owned(),
        name: "dry-developer".to_owned(),
        row: "Oven".to_owned(),
        repos: Vec::new(),
        word: None,
        goes_on: false,
        leaves: None,
        said: TakeSaid::default(),
    };
    desk.write_as("developer", taken)?;
    let mut co = desk.co("developer");
    assert!(!co.tell_owner(&desk.task, "The oven is in.".into(), None, bare)?);
    assert!(!co.tell_owner(
        &desk.task,
        "Reviews came late.".into(),
        late(TimePart::Reviews),
        bare
    )?);
    assert!(!co.tell_owner(
        &desk.task,
        "A run waited.".into(),
        late(TimePart::Queues),
        bare
    )?);
    let refusal = desk
        .co("architect")
        .tell_owner(&desk.task, "Not my row.".into(), late(TimePart::Work), bare)
        .refused();
    assert!(refusal.contains("never took `Oven`"), "{refusal}");
    let anew = Assigned {
        role: "developer".to_owned(),
        member: "local_anew".to_owned(),
        name: "dry-developer".to_owned(),
        repo: None,
        reviews: String::new(),
    };
    desk.write_as("manager", anew)?;
    assert!(!desk.co("anew").tell_owner(
        &desk.task,
        "The oven came late.".into(),
        late(TimePart::Work),
        bare
    )?);
    let task = desk.store().load(&desk.task)?;
    let newest = task.late_answer("Oven").ok_or("no answer")?;
    assert_eq!(newest.told.text, "The oven came late.");
    assert_eq!(task.late_answer("Door").map(|note| note.line), None);
    Ok(())
}
