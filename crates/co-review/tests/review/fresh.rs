//! Whose memory still holds a row they ended, until they begin an empty conversation.

use std::collections::BTreeSet;
use std::error::Error;
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

use co_core::{At, Every, Finished, ForWhom, MANAGER, TEAM_LEAD};
use co_review::fresh::{Due, EndedRow, HandOver};
use co_review::next_piece::PieceAsk::Ended;
use co_store::raised::Stands;
use co_store::roster::{Began, Change, Roster};
use jiff::Timestamp;

use crate::fixture::{Desk, LATER, Outcome, Refused as _, question};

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
            seen: None,
            parts: Vec::new(),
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

/// Breaks: begin anew at the first end, and what the member knows of its half-written row goes; or read the plan
/// without the questions, and a row whose question is answered passes for one that waits; or with the owner's hold, and
/// the row goes on after it without what the member knew.
#[test]
fn a_member_keeps_its_memory_while_it_writes_a_row_it_took_beside() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    // It takes B with it: both fit into what a member may hold.
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.logs_end("dev-row", "A", None)?;
    fs::write(
        desk.path("plan.md"),
        desk.file("plan.md").replacen("| open |", "| done |", 1),
    )?;
    let begins = || -> Outcome<Vec<String>> {
        let roster = Roster::of(desk.store())?;
        let due = desk.co("dev-row").due_fresh(&roster, Path::new("/work"))?;
        Ok(due.into_values().map(|due| due.ended.row).collect())
    };
    assert_eq!(desk.awaiting()?.len(), 1, "it takes nothing new");
    assert_eq!(begins()?, [""; 0], "it writes B");
    desk.staff(Change::Held {
        at: LATER.parse()?,
        entry: "W-0001".to_owned(),
        words: "stop all but F".to_owned(),
        except: BTreeSet::from([format!("{}/F", desk.task)]),
    })?;
    assert_eq!(begins()?, [""; 0], "B goes on after the hold");
    let plan = desk.file("plan.md");
    let (before, after) = plan.rsplit_once("| any |").ok_or("B waits for nothing")?;
    fs::write(desk.path("plan.md"), format!("{before}| Q-0001 |{after}"))?;
    desk.questions.0.replace(None);
    begins().expect_err("nobody tells the questions");
    let open = Stands::Open {
        asker: "local_dev".to_owned(),
        what: "Which colour?".to_owned(),
        beside: Vec::new(),
    };
    for (stands, begun) in [
        (open, vec!["A".to_owned()]),
        (Stands::Ended(HEARD.parse()?), Vec::new()),
    ] {
        desk.questions.0.replace(Some(vec![question("Q-0001", stands)?]));
        assert_eq!(begins()?, begun, "B waits for a question that is open, then answered");
    }
    desk.linked_to(&desk.task, "https://github.com/acme/shop/pull/12")?;
    assert_eq!(begins()?, ["A"], "B is in review");
    Ok(())
}

/// Break: take any note for this end's, and the member begins anew with what it wrote days ago.
#[test]
fn a_note_counts_once_it_says_something_after_the_end() -> Outcome {
    let work = tempfile::tempdir()?;
    let HandOver(path) = HandOver::of(work.path(), "dev-row");
    let ended: SystemTime = Timestamp::from(LATER.parse::<At>()?).into();
    let noted = || Ok::<_, Box<dyn Error>>(HandOver::of(work.path(), "dev-row").written_since(LATER.parse()?));
    assert!(!noted()?, "there is none");
    fs::create_dir(path.parent().ok_or("a folder")?)?;
    for (text, written, counts) in [
        ("", ended + Duration::from_secs(1), false),
        ("Go on with B", ended - Duration::from_secs(1), false),
        ("Go on with B", ended + Duration::from_secs(1), true),
    ] {
        fs::write(&path, text)?;
        File::options().write(true).open(&path)?.set_modified(written)?;
        assert_eq!(noted()?, counts, "{text:?}");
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

/// Break: count the note from the row's end alone, and a member that worked on after it loses what it did since.
#[test]
fn a_note_older_than_what_the_member_wrote_since_is_asked_for_anew() -> Outcome {
    let work = tempfile::tempdir()?;
    let mut desk = desk(ForWhom::Every(Every::All))?;
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let ended: Timestamp = LATER.parse()?;
    desk.go_to(ended);
    desk.logs_end("dev-row", "A", None)?;
    let HandOver(note) = HandOver::of(work.path(), "dev-row");
    fs::create_dir(note.parent().ok_or("a folder")?)?;
    fs::write(&note, "Go on with B")?;
    let noted = |desk: &Desk, minutes: u64| -> Outcome<Vec<bool>> {
        let written = SystemTime::from(ended) + Duration::from_secs(60 * minutes);
        File::options().write(true).open(&note)?.set_modified(written)?;
        let due = desk.co("dev-row").due_fresh(&Roster::of(desk.store())?, work.path())?;
        Ok(due.values().map(Due::noted).collect())
    };
    assert_eq!(noted(&desk, 5)?, [true]);
    desk.go_to(ended + Duration::from_secs(60 * 10));
    desk.linked_to(&desk.task, "https://github.com/acme/shop/pull/12")?;
    assert_eq!(noted(&desk, 5)?, [false], "it opened a request since");
    assert_eq!(noted(&desk, 15)?, [true]);
    Ok(())
}
