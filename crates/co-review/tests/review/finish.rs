//! `co finish`: what ends a row and what keeps it open, who ends it, and which rows that opens.

use std::fs;
use std::slice;

use co_core::{Body, Finished, PrLinked, PrSettled, PrState};
use co_fixtures::github::FakeGitHub;
use co_fixtures::pr;
use co_fixtures::tasks::pull;
use co_review::company::CompanyError;
use co_review::finish::{Closed, Finish, How, Proof};
use co_store::task::{Task, Tasks as _};

use crate::fixture::{Desk, Outcome, Refused};

/// The pull request that a row of these tests leaves.
const ONE: &str = pr!(21);
const TWO: &str = pr!(22);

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
    let closed = desk.ended("dev-row", "A", How::Done(&[]))?;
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
    desk.ended("dev-row", "A", How::Done(&result))?;
    let events = desk.task()?.events.len();
    let Finish::Over { row, at: Some((_, by)) } = desk.ends("dev-row", "A", How::Done(&result))? else {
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
    let refused = desk.ends("dev-row", "A", How::Done(&[])).refused();
    assert!(
        refused.starts_with(&format!("nothing shows what row A of {} leaves", desk.task)),
        "{refused}"
    );
    desk.linked_by("dev-row", ONE)?;
    let missing = Proof::File(desk.path("report.md"));
    fs::write(desk.path("found.md"), "found\n")?;
    let found = Proof::File(desk.path("found.md"));
    let refused = desk.ends("dev-row", "A", How::Done(slice::from_ref(&found))).refused();
    assert_eq!(
        refused,
        format!(
            "row A of {} has open pull requests. Each is merged or closed first:\n- {ONE}",
            desk.task
        )
    );
    desk.settled("dev-row", ONE, PrState::Closed)?;
    let refused = desk
        .ends("dev-row", "A", How::Done(&[Proof::Request(pull(ONE))]))
        .refused();
    assert_eq!(
        refused,
        format!("{ONE} was closed without a merge: name what came in its place.")
    );
    let refused = desk.ends("dev-row", "A", How::Done(&[missing])).refused();
    assert!(refused.starts_with("no file stands at "), "{refused}");
    assert_eq!(
        desk.ended("dev-row", "A", How::Done(slice::from_ref(&found)))?.results,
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
    let refused = desk.ends("dev-row", "A", How::Done(&[])).refused();
    assert!(
        refused.contains(&format!("- {TWO}\nOne that belongs to another row")),
        "{refused}"
    );
    let one = [Proof::Request(pull(ONE))];
    assert_eq!(desk.ended("dev-row", "A", How::Done(&one))?.results, [ONE]);
    desk.settled("dev-row", TWO, PrState::Merged)?;
    assert_eq!(desk.ended("dev-row", "B", How::Done(&[]))?.results, [TWO]);
    Ok(())
}

/// Break: let any member of the task end a row, or its owner give it up.
#[test]
fn an_owner_or_a_lead_ends_a_row_and_a_lead_alone_gives_one_up() -> Outcome {
    let desk = desk(&["| A. one | dev-row | | open |", "| B. two | dev-two | A | open |"])?;
    desk.settled("dev-row", ONE, PrState::Merged)?;
    let refused = desk.ends("dev-two", "A", How::Done(&[])).refused();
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
    let closed = desk.ended("dev-row", "A", How::Done(&[]))?;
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
    let refused = desk.ends("dev-row", "A", How::Done(&[])).refused();
    assert!(refused.contains("has no `state` column"), "{refused}");
    Ok(())
}
