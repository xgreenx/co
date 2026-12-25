//! Whose memory still holds a row they ended, until they begin an empty conversation.

use co_core::{Every, Finished, ForWhom, MANAGER, TEAM_LEAD};
use co_review::fresh::EndedRow;
use co_review::next_piece::PieceAsk::Ended;
use co_store::roster::{Began, Change, Roster};

use crate::fixture::{Desk, LATER, Outcome, Refused as _};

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

/// Breaks: leave out the settings' word, the manager's or the team lead's role, or what `co` knows of the session, and one that nothing tells to
/// begin anew hears of no work again.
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

/// Breaks: take a row, or name one, without a look at who begins an empty conversation first.
#[test]
fn a_member_that_waits_takes_no_row_and_hears_of_none() -> Outcome {
    let all = || ForWhom::Every(Every::All);
    let desk = desk(all())?.naming(all());
    desk.plan(&[("F", "free (developer)", "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    desk.logs_end("dev-row", "A", None)?;
    let refused = desk.co("dev-row").take(desk.id(), "F").refused();
    assert!(refused.starts_with("you ended row A of "), "{refused}");
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    desk.begins("dev-row", "c-2", CLEARED, true)?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("F"));
    desk.co("dev-row").take(desk.id(), "F")?;
    Ok(())
}
