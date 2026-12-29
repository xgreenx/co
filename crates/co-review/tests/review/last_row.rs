//! The leads hear once that a member has no row left to start: at the pull request for its last one, or at the end of a
//! row that had none.

use std::fs;

use co_core::{
    PrLinked,
    PrSettled,
    PrState,
    PrTagged,
    ScopePlaces,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_review::{
    last_row::LastRow,
    plan::HandFile,
};

use crate::fixture::{
    Desk,
    Outcome,
};

/// The member the cases follow.
const DEV: &str = "local_dev-row";

/// Its first pull request and its second.
const ONE: &str = pr!(21);
const TWO: &str = pr!(22);

/// A desk with dev-row and dev-two on the staff.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    for key in ["dev-row", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    Ok(desk)
}

impl Desk {
    /// The plan of `rows`, each its id, owner cell, the rows it waits for and state.
    pub(crate) fn plan(&self, rows: &[(&str, &str, &str, &str)]) -> Outcome {
        self.plan_of(&self.task, rows)
    }

    /// The plan of `task` with `rows`, as [`Desk::plan`] writes it.
    pub(crate) fn plan_of(
        &self,
        task: &str,
        rows: &[(&str, &str, &str, &str)],
    ) -> Outcome {
        let mut text =
            "| task | owner | files it owns | after | state | points |\n|---|---|---|---|---|---|\n".to_owned();
        for (id, owner, after, state) in rows {
            text += &format!(
                "| {id}. work | {owner} | docs/flow.md | {after} | {state} | 1 |\n"
            );
        }
        Ok(fs::write(
            self.store().root().join(task).join("plan.md"),
            text,
        )?)
    }

    fn linked(&self, url: &str) -> Outcome {
        self.linked_to(&self.task, url)
    }

    /// `url` linked to `task` by dev-row.
    pub(crate) fn linked_to(&self, task: &str, url: &str) -> Outcome {
        self.write_to(
            task,
            "dev-row",
            PrLinked {
                url: pull(url).into(),
                author: String::new(),
            },
        )
    }

    /// What the leads hear of dev-row after a write closed its rows `ended`, or after a link for none.
    fn heard(&self, ended: &[&str]) -> Outcome<Option<LastRow>> {
        let ended: Vec<String> = ended.iter().map(|row| (*row).to_owned()).collect();
        Ok(self
            .co("dev-row")
            .last_row(&self.task.parse()?, DEV, &ended)?)
    }
}

/// Break: drop the record, and the leads hear it at every link and again at the row's end; read it by the member alone,
/// and nobody hears of its next row.
#[test]
fn the_leads_hear_of_the_last_row_at_its_pull_request_and_once() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("F", "free (developer)", "any", "open"),
    ])?;
    desk.linked(ONE)?;
    let said = desk.heard(&[])?.map(|last| last.to_string());
    let line = format!(
        "dev-row owns 1 open row and has 1 open pull request; no other row waits for them. Free rows that fit: {} F.",
        desk.task
    );
    assert_eq!(said, Some(line));
    assert_eq!(desk.heard(&[])?, None, "a second link");
    desk.plan(&[("A", "dev-row", "any", "done")])?;
    assert_eq!(desk.heard(&["A"])?, None, "its end");
    desk.plan(&[("B", "dev-row", "any", "open")])?;
    assert!(desk.heard(&[])?.is_some(), "the next row");
    Ok(())
}

/// Break: count no pull request, a settled one, or a row another member owns too, and the count is off by one.
#[test]
fn a_row_with_no_open_pull_request_is_left_to_start() -> Outcome {
    let desk = desk()?;
    let shared = ("C", "dev-row, dev-two", "any", "open");
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
        shared,
    ])?;
    desk.linked(ONE)?;
    assert_eq!(desk.heard(&[])?, None, "B has none");
    desk.write_as(
        "manager",
        PrSettled {
            url: pull(ONE).into(),
            state: PrState::Merged,
        },
    )?;
    desk.linked(TWO)?;
    assert_eq!(desk.heard(&[])?, None, "one is merged");
    desk.plan(&[("B", "dev-row", "any", "open"), shared])?;
    let last = desk.heard(&[])?.ok_or("nobody heard")?;
    assert_eq!((last.rows, last.prs), (1, 1));
    Ok(())
}

/// Break: count a waiting row as one to start, and the leads hear nothing; leave its name out, and they do not know
/// what holds it.
#[test]
fn a_row_that_waits_for_an_open_row_is_named_and_not_counted() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "A", "open"),
    ])?;
    desk.linked(ONE)?;
    let last = desk.heard(&[])?.ok_or("nobody heard")?.to_string();
    assert_eq!(
        last,
        "dev-row owns 2 open rows and has 1 open pull request; `B` waits for `A`. Free rows that fit: none."
    );
    Ok(())
}

/// Break: read a wait from the owner cell, and a row that only its words call a waiting one is none to start.
#[test]
fn a_wait_in_the_owner_cell_is_none() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row, after A", "any", "open"),
    ])?;
    desk.linked(ONE)?;
    assert_eq!(desk.heard(&[])?, None);
    Ok(())
}

/// Break: speak at a link alone, and a row that ends with no pull request leaves its owner idle unheard.
#[test]
fn the_end_of_a_row_without_a_pull_request_is_heard() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "done"),
        ("B", "dev-row", "any", "open"),
    ])?;
    assert_eq!(desk.heard(&["A"])?, None, "B is left");
    desk.plan(&[
        ("A", "dev-row", "any", "done"),
        ("B", "dev-row", "any", "done"),
    ])?;
    let last = desk.heard(&["B"])?.ok_or("nobody heard")?.to_string();
    assert_eq!(last, "dev-row owns no open row. Free rows that fit: none.");
    Ok(())
}

/// Break: ask for no row of the task's own, and a pull request beside every plan is heard as a last row.
#[test]
fn a_pull_request_of_a_member_with_no_row_there_is_not_heard() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-two", "any", "open")])?;
    desk.linked(ONE)?;
    assert_eq!(desk.heard(&[])?, None);
    Ok(())
}

/// Break: take a design that names no row for the work of one.
#[test]
fn a_design_takes_no_row_off() -> Outcome {
    for design in [false, true] {
        let desk = desk()?;
        desk.plan(&[("A", "dev-row", "any", "open")])?;
        desk.linked(ONE)?;
        let seat = PrTagged {
            url: pull(ONE).into(),
            importance: "design:architect".to_owned(),
            groups: vec![vec!["architect".to_owned()]],
            holds: ScopePlaces::default(),
        };
        if design {
            desk.write_as("manager", seat)?;
        }
        assert_eq!(desk.heard(&[])?.is_none(), design);
    }
    Ok(())
}

/// Break: sum the pull requests over all tasks, and two of one task hide a row of another.
#[test]
fn a_pull_request_takes_a_row_off_in_its_own_task_alone() -> Outcome {
    let desk = desk()?;
    let other = desk.open_task("Another")?;
    desk.plan(&[("A", "dev-row", "any", "open")])?;
    let plan = desk.file("plan.md");
    fs::write(desk.store().root().join(&other).join("plan.md"), plan)?;
    desk.linked(ONE)?;
    desk.linked(TWO)?;
    assert_eq!(desk.heard(&[])?, None, "the other task's row has none");
    desk.linked_to(&other, pr!(23))?;
    assert!(desk.heard(&[])?.is_some());
    Ok(())
}

/// Break: read the wait from the `after` cell alone, and a held row is one to start; or take a state of no
/// known form for open.
#[test]
fn a_row_whose_state_says_it_waits_is_none_to_start() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "held (P-1)"),
        ("C", "dev-row", "any", "waiting"),
        ("F", "free (developer)", "any", "held (P-2)"),
    ])?;
    assert_eq!(desk.heard(&[])?, None, "A has no pull request yet");
    desk.linked(ONE)?;
    let last = desk.heard(&[])?.ok_or("nobody heard")?.to_string();
    assert_eq!(
        last,
        "dev-row owns 3 open rows and has 1 open pull request; `B` is held (P-1); `C` is waiting. Free rows \
         that fit: none."
    );
    Ok(())
}

/// Break: take every end for a new state, and a member whose rest was in review before is told of at each end.
#[test]
fn an_end_that_leaves_the_rest_as_it_was_is_not_heard() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "done"),
        ("B", "dev-row", "any", "open"),
    ])?;
    desk.linked(ONE)?;
    desk.linked(TWO)?;
    assert_eq!(desk.heard(&["A"])?, None);
    Ok(())
}

/// Break: read the record without its member, and a second member with a row of the same id is never heard of.
#[test]
fn the_record_of_one_member_silences_no_other() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-row", "any", "done")])?;
    assert!(desk.heard(&["A"])?.is_some());
    let two = desk.co("dev-two").last_row(
        &desk.task.parse()?,
        "local_dev-two",
        &["A".to_owned()],
    )?;
    assert!(two.is_some());
    Ok(())
}

/// Break: compare the rows for equality, and the end of one of two rows heard of is heard again.
#[test]
fn the_end_of_one_of_the_rows_heard_of_is_not_heard_again() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
    ])?;
    desk.linked(ONE)?;
    desk.linked(TWO)?;
    assert!(desk.heard(&[])?.is_some());
    for url in [ONE, TWO] {
        desk.write_as(
            "manager",
            PrSettled {
                url: pull(url).into(),
                state: PrState::Merged,
            },
        )?;
    }
    desk.plan(&[
        ("A", "dev-row", "any", "done"),
        ("B", "dev-row", "any", "done"),
    ])?;
    assert_eq!(desk.heard(&["B"])?, None);
    Ok(())
}

/// Break: offer a free row that waits for an open one.
#[test]
fn a_free_row_that_waits_is_not_named() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("F", "free (developer)", "A", "open"),
    ])?;
    desk.linked(ONE)?;
    let last = desk.heard(&[])?.ok_or("nobody heard")?;
    assert!(last.free.is_empty(), "{last}");
    Ok(())
}

/// Two decided features; the plan's one open row serves `Files`.
const SPEC: &str = "## Chat\n\n| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. | |\n\
                    | Files | Pictures open in it. | |\n";

/// Breaks: count dev-row among those who rest, or the members of another role, and `resting` is not 1; list a feature
/// an open row names, and `Files` stands beside `Talk`; leave the features out of the text, and the line ends without
/// them.
#[test]
fn the_leads_hear_how_many_of_the_role_rest_and_which_decided_features_have_no_row()
-> Outcome {
    let desk = desk()?;
    desk.hire("rev-other", "reviewer", "claude")?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    fs::write(
        desk.path("plan.md"),
        "| task | owner | files it owns | after | feature | state |\n|---|---|---|---|---|---|\n\
         | A. work | dev-row | docs/flow.md | any | Files | open |\n",
    )?;
    desk.linked(ONE)?;

    let heard = desk
        .heard(&[])?
        .ok_or("the leads hear of dev-row's last row")?;

    let talk = format!("{}/Talk", desk.task);
    assert_eq!(
        (heard.resting, heard.unbuilt.clone()),
        (1, vec![talk.clone()])
    );
    let said = heard.to_string();
    assert!(
        said.ends_with(&format!(
            "1 other of its role rests. Decided features without a row: {talk}."
        )),
        "{said}"
    );
    Ok(())
}

/// Break: list every feature of the spec, and a plan whose rows serve them all still names some.
#[test]
fn with_every_decided_feature_in_a_row_none_is_named() -> Outcome {
    let desk = desk()?;
    desk.co("team-lead")
        .plan(&desk.rewrite(HandFile::Spec, SPEC, None))?;
    fs::write(
        desk.path("plan.md"),
        "| task | owner | files it owns | after | feature | state |\n|---|---|---|---|---|---|\n\
         | A. work | dev-row | docs/flow.md | any | Files | open |\n\
         | B. talk | dev-two | docs/flow.md | any | Talk | open |\n",
    )?;
    desk.linked(ONE)?;

    let heard = desk
        .heard(&[])?
        .ok_or("the leads hear of dev-row's last row")?;

    assert_eq!(heard.unbuilt, Vec::<String>::new());
    Ok(())
}
