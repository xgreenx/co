//! `co finish`: what ends a row and what keeps it open, who ends it, and which rows that opens.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::slice;
use std::sync::LazyLock;

use co_core::{Body, Finished, PrLinked, PrRow, PrSettled, PrState};
use co_fixtures::github::{Batch, FakeGitHub};
use co_fixtures::pr;
use co_fixtures::tasks::pull;
use co_review::company::CompanyError;
use co_review::finish::{Closed, Done, Finish, How, LiveLook, Proof};
use co_store::page::Page;
use co_store::task::{Task, Tasks as _};

use crate::fixture::{Desk, Outcome, Refused};

/// The pull request that a row of these tests leaves.
const ONE: &str = pr!(21);
const TWO: &str = pr!(22);
/// What was seen of a row live.
const LOOK: &str = "`co next` on the installed program: it names the row";

/// A row done, with `results` and a look at it live.
fn done(results: &[Proof]) -> How<'_> {
    static SEEN: LazyLock<LiveLook> = LazyLock::new(|| LOOK.parse().expect("a look"));
    How::Done(Done {
        results,
        seen: Some(&SEEN),
    })
}

/// A task whose plan has `lines`, each with a label, an owner, an `after` cell and a state, and dev-row and dev-two on
/// the staff.
fn desk(lines: &[&str]) -> Outcome<Desk> {
    let desk = Desk::open()?;
    for name in ["dev-row", "dev-two"] {
        desk.hire(name, "developer", "claude")?;
    }
    let table = "| task | owner | after | state |\n|---|---|---|---|\n";
    fs::write(desk.path("plan.md"), format!("{table}{}\n", lines.join("\n")))?;
    Ok(desk)
}

impl Desk {
    fn task(&self) -> Outcome<Task> {
        Ok(self.store().load(&self.task)?)
    }

    /// `key` links `url`, which then stands as `state`.
    fn settled(&self, key: &str, url: &str, state: PrState) -> Outcome {
        self.linked_by(key, url)?;
        let url = pull(url);
        self.write_as("manager", PrSettled { url, state })
    }

    fn linked_by(&self, key: &str, url: &str) -> Outcome {
        let (url, author) = (pull(url), String::new());
        self.write_as(key, PrLinked { url, author })
    }

    fn ends(&self, key: &str, row: &str, how: How<'_>) -> Result<Finish, CompanyError> {
        self.co(key).finish(self.id(), row, how, None::<&FakeGitHub>)
    }

    /// The end of `row`, which `key` calls and which goes through.
    fn ended(&self, key: &str, row: &str, how: How<'_>) -> Outcome<Closed> {
        match self.ends(key, row, how)? {
            Finish::Closed(closed) => Ok(*closed),
            Finish::Over { row, .. } => Err(format!("{} was over", row.id()).into()),
        }
    }
}

/// The other rows of `closed`, each as `T-0001 B`.
fn others(closed: &Closed) -> Vec<String> {
    closed
        .others
        .iter()
        .map(|(task, row)| format!("{task} {}", row.id()))
        .collect()
}

/// Break: leave out the event, and the log does not say what the row left; end every row of the plan.
#[test]
fn a_merged_request_of_the_owner_ends_the_row_and_the_log_says_so() -> Outcome {
    let desk = desk(&[
        "| A. one | free (developer) | | open |",
        "| B. two | dev-two | A | waiting |",
    ])?;
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    let closed = desk.ended("dev-row", "A", done(&[]))?;
    assert_eq!(closed.results, [ONE]);
    assert_eq!(others(&closed), [format!("{} B", desk.task)]);
    let plan = desk.file("plan.md");
    assert!(
        plan.contains("| A. one | dev-row (took; was free (developer)) | | done |"),
        "{plan}"
    );
    assert!(plan.contains("| B. two | dev-two | A | waiting |"), "{plan}");
    let finished = Finished {
        row: "A".into(),
        results: vec![ONE.into()],
        dropped: None,
        seen: Some(LOOK.into()),
    };
    let task = desk.task()?;
    let said = task
        .events
        .iter()
        .filter(|event| event.body == Body::from(finished.clone()));
    assert_eq!(said.count(), 1);
    Ok(())
}

/// Break: write the event before the look at the state, and a second call rings everybody again.
#[test]
fn a_second_call_writes_nothing() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |"])?;
    let result = [Proof::Request(pull(ONE))];
    desk.settled("dev-row", ONE, PrState::Merged)?;
    desk.ended("dev-row", "A", done(&result))?;
    let events = desk.task()?.events.len();
    let Finish::Over { row, at: Some((_, by)) } = desk.ends("dev-row", "A", done(&result))? else {
        return Err("the row ended twice".into());
    };
    assert_eq!((row.id(), by.as_str()), ("A", "dev-row"));
    assert_eq!(desk.task()?.events.len(), events);
    Ok(())
}

/// Break: take a row's word for its end: with nothing merged, with an open request, or with one closed unmerged.
#[test]
fn a_row_with_nothing_to_show_or_an_open_request_stays() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |"])?;
    let refused = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(
        refused.starts_with(&format!("nothing shows what row A of {} leaves", desk.task)),
        "{refused}"
    );
    desk.linked_by("dev-row", ONE)?;
    let missing = Proof::File(desk.path("report.md"));
    fs::write(desk.path("found.md"), "found\n")?;
    let found = Proof::File(desk.path("found.md"));
    let refused = desk.ends("dev-row", "A", done(slice::from_ref(&found))).refused();
    assert_eq!(
        refused,
        format!(
            "row A of {} has open pull requests. Each is merged or closed first:\n- {ONE}",
            desk.task
        )
    );
    desk.settled("dev-row", ONE, PrState::Closed)?;
    let refused = desk.ends("dev-row", "A", done(&[Proof::Request(pull(ONE))])).refused();
    assert_eq!(
        refused,
        format!("{ONE} was closed without a merge: name what came in its place.")
    );
    let refused = desk.ends("dev-row", "A", done(&[missing])).refused();
    assert!(refused.starts_with("no file stands at "), "{refused}");
    assert_eq!(
        desk.ended("dev-row", "A", done(slice::from_ref(&found)))?.results,
        [found.to_string()]
    );
    Ok(())
}

/// Break: hold a row by a request of another row its owner has there, or give one merge to two rows.
#[test]
fn a_request_of_the_owner_s_other_row_holds_no_named_result() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |", "| B. two | dev-row | | open |"])?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    desk.linked_by("dev-row", TWO)?;
    let refused = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(
        refused.contains(&format!("- {TWO}\nOne that belongs to another row")),
        "{refused}"
    );
    let one = [Proof::Request(pull(ONE))];
    assert_eq!(desk.ended("dev-row", "A", done(&one))?.results, [ONE]);
    desk.settled("dev-row", TWO, PrState::Merged)?;
    let two = [Proof::Request(pull(TWO))];
    assert_eq!(desk.ended("dev-row", "B", done(&two))?.results, [TWO]);
    Ok(())
}

/// Break: count each request of the owner, whatever row its link names.
#[test]
fn a_request_linked_for_a_row_holds_and_ends_that_row_alone() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |", "| B. two | dev-row | | open |"])?;
    let linked_for = |url: &str, row: &str| -> Outcome {
        desk.linked_by("dev-row", url)?;
        let (url, row, beside) = (pull(url), row.to_owned(), Vec::new());
        desk.write_as("dev-row", PrRow { url, row, beside })
    };
    linked_for(ONE, "A")?;
    linked_for(TWO, "B")?;
    let refused = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(refused.contains(ONE) && !refused.contains(TWO), "{refused}");
    let (url, state) = (pull(ONE), PrState::Merged);
    desk.write_as("manager", PrSettled { url, state })?;
    assert_eq!(desk.ended("dev-row", "A", done(&[]))?.results, [ONE]);
    let named = [Proof::Request(pull(ONE))];
    let refused = desk.ends("dev-row", "B", done(&named)).refused();
    assert!(refused.contains(TWO), "{refused}");
    Ok(())
}

/// Breaks: end the called row alone; end one that waits, has another request open or is another member's; let the end of
/// one row take the request from a row that stayed; tell of no row that waited for a joined one.
#[test]
fn a_merged_request_ends_each_row_of_its_owner_that_owes_nothing_else() -> Outcome {
    let desk = desk(&[
        "| A. one | dev-row | | open |",
        "| B. two | dev-row | | open |",
        "| C. three | dev-row | | open |",
        "| D. four | dev-row | F | open |",
        "| E. five | dev-two | | open |",
        "| F. six | dev-two | | open |",
        "| G. seven | dev-two | B | open |",
    ])?;
    desk.linked_by("dev-row", ONE)?;
    desk.linked_by("dev-row", TWO)?;
    let linked_for = |url: &str, row: &str, beside: &[&str]| {
        let (url, row) = (pull(url), row.to_owned());
        let beside = beside.iter().map(|&one| one.to_owned()).collect();
        desk.write_as("dev-row", PrRow { url, row, beside })
    };
    linked_for(ONE, "E", &["A", "B", "C", "D"])?;
    linked_for(TWO, "C", &[])?;
    let merged = |url: &str| {
        let (url, state) = (pull(url), PrState::Merged);
        desk.write_as("manager", PrSettled { url, state })
    };
    merged(ONE)?;
    let closed = desk.ended("dev-row", "A", done(&[]))?;
    let joined: Vec<(&str, &[String])> = closed
        .joined
        .iter()
        .map(|(row, left)| (row.id(), left.as_slice()))
        .collect();
    assert_eq!(joined, [("B", [ONE.to_owned()].as_slice())]);
    assert!(closed.to_string().contains("row B is done with it."), "{closed}");
    assert_eq!(others(&closed), [format!("{} G", desk.task)]);
    let plan = desk.file("plan.md");
    for (row, state) in [
        ("A. one", "done"),
        ("B. two", "done"),
        ("C. three", "open"),
        ("D. four", "open"),
        ("E. five", "open"),
    ] {
        let line = plan.lines().find(|line| line.contains(row)).unwrap_or_default();
        assert!(line.ends_with(&format!("| {state} |")), "{line}");
    }
    let ends = |task: &Task| {
        let ends = task
            .events
            .iter()
            .filter(|event| matches!(event.body, Body::Finished(_)));
        ends.count()
    };
    assert_eq!(ends(&desk.task()?), 2);
    merged(TWO)?;
    let last = desk.ended("dev-row", "C", done(&[]))?;
    assert_eq!(
        (last.results, last.joined.len()),
        (vec![ONE.to_owned(), TWO.to_owned()], 0)
    );
    Ok(())
}

/// Break: let any member of the task end a row, or its owner give it up.
#[test]
fn an_owner_or_a_lead_ends_a_row_and_a_lead_alone_gives_one_up() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |", "| B. two | dev-two | A | open |"])?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    let refused = desk.ends("dev-two", "A", done(&[])).refused();
    assert!(refused.contains("is ended by its owner or the team lead"), "{refused}");
    let refused = desk.ends("dev-row", "A", How::Dropped("no use")).refused();
    assert!(refused.contains("gives a row up"), "{refused}");
    let closed = desk.ended("team-lead", "A", How::Dropped("no use"))?;
    assert_eq!(
        (closed.results.len(), others(&closed)),
        (0, vec![format!("{} B", desk.task)])
    );
    assert!(desk.file("plan.md").contains("| A. one | dev-row | | dropped |"));
    Ok(())
}

/// Break: name a row that waits for something else too, one a person holds, or none of another task's.
#[test]
fn only_a_row_that_waited_for_this_one_alone_starts() -> Outcome {
    let desk = desk(&[
        "| A. one | dev-row | | open |",
        "| B. two | dev-two | | open |",
        "| C. three | dev-two | A, B | waiting |",
        "| D. four | dev-two | A | parked (a yes) |",
    ])?;
    let other = desk.open_task("Another")?;
    let plan = format!(
        "| task | owner | after | state |\n|---|---|---|---|\n| E. five | dev-two | {} A | waiting |\n",
        desk.task
    );
    fs::write(desk.store().root().join(&other).join("plan.md"), plan)?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    let closed = desk.ended("dev-row", "A", done(&[Proof::Request(pull(ONE))]))?;
    assert_eq!(others(&closed), [format!("{other} E")]);
    Ok(())
}

/// Break: write `done` nowhere and say it is written.
#[test]
fn a_row_of_a_table_without_a_state_is_refused() -> Outcome {
    let desk = desk(&[])?;
    fs::write(
        desk.path("plan.md"),
        "| task | owner |\n|---|---|\n| A. one | dev-row |\n",
    )?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    let one = [Proof::Request(pull(ONE))];
    let refused = desk.ends("dev-row", "A", done(&one)).refused();
    assert!(refused.contains("has no `state` column"), "{refused}");
    Ok(())
}

/// Break: take every merged request of the owner for what a row leaves, though nobody took the row.
#[test]
fn a_row_that_nobody_took_ends_by_the_merged_request_it_names() -> Outcome {
    let named = format!("| B. two, {TWO} | dev-row | | open |");
    let desk = desk(&["| A. one | dev-row | | open |", &named])?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    desk.settled("dev-row", TWO, PrState::Merged)?;
    let refused = desk.ends("dev-row", "A", done(&[])).refused();
    assert!(refused.starts_with("nothing shows what row A of"), "{refused}");
    assert_eq!(desk.ended("dev-row", "B", done(&[]))?.results, [TWO]);
    Ok(())
}

/// Break: read how its requests stand before a row is given up.
#[test]
fn a_row_is_given_up_while_github_is_silent() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |"])?;
    desk.linked_by("dev-row", ONE)?;
    let silent = FakeGitHub {
        failing: BTreeSet::from([Batch::PrStates]),
        ..FakeGitHub::default()
    };
    let mut lead = desk.co("team-lead");
    assert!(lead.finish(desk.id(), "A", done(&[]), Some(&silent)).is_err());
    let given_up = lead.finish(desk.id(), "A", How::Dropped("no use"), Some(&silent))?;
    assert!(matches!(given_up, Finish::Closed(_)));
    Ok(())
}

/// Break: keep a file as typed, and the log names one that nobody finds from another folder.
#[test]
fn a_file_is_kept_by_its_whole_path() -> Outcome {
    let from =
        |text: &str| -> Outcome<String> { Ok(text.parse::<Proof>()?.from_folder(Path::new("/work/one")).to_string()) };
    assert_eq!(from("docs/design.md")?, "/work/one/docs/design.md");
    assert_eq!(from("/else/design.md")?, "/else/design.md");
    assert_eq!(from(ONE)?, ONE);
    Ok(())
}

/// Breaks: end a built row with a link alone; ask a row that leaves something to read; lose what was typed.
#[test]
fn a_row_that_changes_a_program_ends_with_what_was_seen_of_it_live() -> Outcome {
    let desk = desk(&[
        "| A. **one** `[build]` | dev-row | | open |",
        "| B. **two** `[no build]` | dev-row | | open |",
        "| C. three | dev-row | | open |",
        "| D. four | dev-row | | open |",
    ])?;
    let unseen = |results| How::Done(Done { results, seen: None });
    let page = [Proof::Link("https://example.org/run/7".into())];
    fs::write(desk.path("found.md"), "found\n")?;
    let found = [Proof::File(desk.path("found.md"))];
    let task = &desk.task;
    for left in [&page, &found] {
        let refused = desk.ends("dev-row", "A", unseen(left)).refused();
        let again = format!("\nco finish {task} A --result \"{}\" --seen \"<", left[0]);
        assert!(refused.contains(&again), "{refused}");
    }
    let refused = desk.ends("dev-row", "C", unseen(&page)).refused();
    assert!(
        refused.starts_with(&format!("row C of {task} changes a program")),
        "{refused}"
    );
    desk.ended("dev-row", "B", unseen(&page))?;
    desk.ended("dev-row", "D", unseen(&found))?;
    assert_eq!(desk.ended("dev-row", "A", done(&page))?.results, [page[0].to_string()]);
    let shown = Page::of(desk.store(), &desk.task()?, None, None)?.to_string();
    assert!(shown.contains(&format!("seen of them live\n  A: {LOOK}\n")), "{shown}");
    Ok(())
}

/// Breaks: take a link, a word or several lines for what was seen.
#[test]
fn a_link_alone_says_nothing_of_what_was_seen() {
    for text in [
        "",
        "works",
        "https://example.org/run/7",
        "see https://example.org/run/7",
        "ran it\nand it worked well",
    ] {
        assert!(text.parse::<LiveLook>().is_err(), "{text:?}");
    }
    assert!(LOOK.parse::<LiveLook>().is_ok());
}
