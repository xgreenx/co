//! Whose memory still holds a row they ended, until they begin an empty conversation.

use std::fs;

use co_core::{Every, Finished, ForWhom, MANAGER, TEAM_LEAD};
use co_review::fresh::EndedRow;
use co_store::roster::{Began, Change, Roster};

use crate::fixture::{Desk, LATER, Outcome};

/// When `co` first heard of a conversation, before [`LATER`].
const HEARD: &str = "2026-12-17T10:30:00+00:00";
/// When a member began an empty one, after it.
const CLEARED: &str = "2026-12-17T11:30:00+00:00";

/// A desk where `served` begin anew, with dev-row and dev-two on the staff.
fn desk(served: ForWhom) -> Outcome<Desk> {
    let desk = Desk::open()?.starting_fresh(served);
    for key in ["dev-row", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    Ok(desk)
}

impl Desk {
    /// The session of `key` runs `conversation` since `at`.
    fn begins(&self, key: &str, conversation: &str, at: &str, empty: bool) -> Outcome {
        self.staff(Change::Began(Began {
            at: at.parse()?,
            session: format!("local_{key}"),
            conversation: conversation.to_owned(),
            empty,
        }))
    }

    /// The log says that `key` ended `row`, given up for `dropped` where that says why.
    fn logs_end(&self, key: &str, row: &str, dropped: Option<&str>) -> Outcome {
        let finished = Finished {
            row: row.to_owned(),
            results: Vec::new(),
            dropped: dropped.map(str::to_owned),
        };
        self.write_as(key, finished)?;
        Ok(())
    }

    /// The sessions that begin an empty conversation before anything new, each with the row it ended.
    fn awaiting(&self) -> Outcome<Vec<(String, EndedRow)>> {
        let roster = Roster::of(self.store())?;
        Ok(self.co("dev-row").awaiting_fresh(&roster)?.into_iter().collect())
    }
}

/// Breaks: compare with no moment, and an old end keeps a member from work for good; count a row given up, and its lead
/// loses its memory for another's row.
#[test]
fn a_member_that_ended_a_row_waits_for_its_empty_conversation() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    desk.begins("dev-two", "c-2", HEARD, false)?;
    assert_eq!(desk.awaiting()?, []);
    let desk = desk.later();
    desk.logs_end("dev-row", "A", None)?;
    desk.logs_end("dev-two", "B", Some("no use"))?;
    let ended = EndedRow {
        task: desk.task.clone(),
        row: "A".to_owned(),
        at: LATER.parse()?,
    };
    assert_eq!(desk.awaiting()?, [("local_dev-row".to_owned(), ended)]);
    desk.begins("dev-row", "c-3", CLEARED, true)?;
    assert_eq!(desk.awaiting()?, []);
    Ok(())
}

/// Breaks: leave out the settings' word, the manager's or the team lead's role, or what `co` knows of the session, and
/// one that nothing tells to begin anew hears of no work again.
#[test]
fn nobody_waits_who_is_not_told_to_begin_anew() -> Outcome {
    let named = |name: &str| ForWhom::Members(vec![name.to_owned()]);
    for (served, role, known) in [
        (named("dev-two"), "developer", true),
        (named("dev-row"), MANAGER, true),
        (named("dev-row"), TEAM_LEAD, true),
        (named("dev-row"), "developer", false),
    ] {
        let desk = desk(served)?;
        desk.hire("dev-row", role, "claude")?;
        if known {
            desk.begins("dev-row", "c-1", HEARD, false)?;
        }
        let desk = desk.later();
        desk.logs_end("dev-row", "A", None)?;
        assert_eq!(desk.awaiting()?, [], "{role}, known: {known}");
    }
    Ok(())
}

/// Break: begin anew at the first end, and what the member knows of its half-written row goes.
#[test]
fn a_member_keeps_its_memory_while_it_writes_a_row_it_took_beside() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    for row in ["A", "B"] {
        desk.co("dev-row").take(desk.id(), row)?;
    }
    desk.logs_end("dev-row", "A", None)?;
    fs::write(
        desk.path("plan.md"),
        desk.file("plan.md").replacen("| open |", "| done |", 1),
    )?;
    let begins = || -> Outcome<Vec<String>> {
        let roster = Roster::of(desk.store())?;
        Ok(desk
            .co("dev-row")
            .free_to_begin(&roster)?
            .into_values()
            .map(|ended| ended.row)
            .collect())
    };
    assert_eq!(desk.awaiting()?.len(), 1, "it takes nothing new");
    assert_eq!(begins()?, [""; 0], "it writes B");
    desk.linked_to(&desk.task, "https://github.com/acme/shop/pull/12")?;
    assert_eq!(begins()?, ["A"], "B is in review");
    Ok(())
}
