//! `co memory learned`: a member of a task says what it learned on it, a note of its own or nothing.

use co_core::{
    Learned,
    NoteId,
};
use co_store::task::Tasks;

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
};

impl Desk {
    /// `key` naming the note `id` on the staffed task: how many events the task's log holds after it.
    fn learns(&self, key: &str, note: Option<NoteId>) -> Outcome<usize> {
        self.co(key).learned(
            &self.task,
            Learned {
                note,
                ..Learned::default()
            },
        )?;
        Ok(self.store().load(&self.task)?.events.len())
    }
}

/// Breaks: take any note's id, and a member answers with a note that is not there; compare no writer, and with another
/// member's.
#[test]
fn a_member_names_a_note_it_wrote() -> Outcome {
    let desk = Desk::open()?;
    let id = desk.note(None, false)?;
    let missing = Learned {
        note: Some("N-0099".parse()?),
        ..Learned::default()
    };
    let missing = desk.co("developer").learned(&desk.task, missing).refused();
    assert!(missing.contains("no note N-0099"), "{missing}");
    let taken = desk
        .co("peer")
        .learned(
            &desk.task,
            Learned {
                note: Some(id),
                ..Learned::default()
            },
        )
        .refused();
    assert!(taken.contains("dry-developer's note"), "{taken}");
    let task = desk.co("developer").learned(
        &desk.task,
        Learned {
            note: Some(id),
            ..Learned::default()
        },
    )?;
    let notes: Vec<NoteId> = task
        .learned
        .get("local_developer")
        .into_iter()
        .flatten()
        .copied()
        .collect();
    assert_eq!(notes, [id]);
    Ok(())
}

/// Break: record every call, and an answer sent again grows the log; drop a note named after `nothing`, and it is lost.
#[test]
fn an_answer_given_again_writes_nothing_and_a_note_after_nothing_is_taken() -> Outcome {
    let desk = Desk::open()?;
    let id = desk.note(None, false)?;
    let nothing = desk.learns("developer", None)?;
    assert_eq!(desk.learns("developer", None)?, nothing);
    let named = desk.learns("developer", Some(id))?;
    assert_eq!(named, nothing + 1);
    assert_eq!(desk.learns("developer", Some(id))?, named);
    assert_eq!(desk.learns("developer", None)?, named);
    Ok(())
}
