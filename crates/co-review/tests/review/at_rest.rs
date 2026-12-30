//! What a member that comes to rest is told of: the rows it took that nothing moves on, and the words that say so.

use std::{
    collections::BTreeSet,
    fs,
    time::Duration,
};

use co_core::{
    Published,
    QuestionId,
    StaffLimits,
    TaskId,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_messages::messages::mailroom::OpenAsk;
use co_review::{
    at_rest::{
        AtRest,
        Heard,
        Moves,
    },
    free::FreeRow,
};
use co_store::{
    raised::{
        Answer,
        Stands,
    },
    roster::Roster,
    task::Tasks as _,
};
use jiff::SignedDuration;

use crate::fixture::{
    Desk,
    LATER,
    Outcome,
    question,
    unanswered,
};

impl Desk {
    /// The rows of the member `name` that nothing moves on, `moved` told as the tasks that something does.
    fn standing(&self, name: &str, moved: &BTreeSet<TaskId>) -> Outcome<Vec<FreeRow>> {
        let roster = Roster::of(self.store())?;
        let member = roster
            .by_session(&format!("local_{name}"))
            .ok_or("no member")?;
        let moves = Moves {
            runs: moved.iter().map(|task| (task.clone(), None)).collect(),
            ..Moves::default()
        };
        Ok(self.co(name).standing_still(member, &roster, &moves)?)
    }
}

/// Breaks: count a row that nobody took yet, one of another member, one whose request is open, also where the daemon
/// tells that it leaves something to write, or one of a task that something moves on; let an open ask from before the take keep it silent.
#[test]
fn a_row_its_member_took_stands_still_until_a_request_a_wait_or_a_run_moves_it() -> Outcome
{
    let desk = Desk::open()?;
    for key in ["dev-row", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
        ("C", "dev-two", "any", "open"),
    ])?;
    let still = |moved: &BTreeSet<TaskId>| -> Outcome<Vec<String>> {
        let rows = desk.standing("dev-row", moved)?;
        Ok(rows.iter().map(|one| one.row.id().to_owned()).collect())
    };
    let none = BTreeSet::new();
    let task: TaskId = desk.task.parse()?;
    assert_eq!(still(&none)?, Vec::<String>::new(), "none is taken");
    desk.co("dev-row").take(&task, "A")?;
    desk.co("dev-two").take(&task, "C")?;
    assert_eq!(still(&none)?, ["A"]);
    let rest = AtRest {
        rows: desk.standing("dev-row", &none)?,
        ..AtRest::default()
    };
    assert_eq!(
        rest.to_string(),
        format!(
            "{task} A, which you took, has no open request, no run and nothing it waits for: Work. Go on with it, or say \
             what holds it: send that with `--ask`, or let the row go with `co leave {task}/A \"<question>\"`. If \
             you can't get to it, give it back: `co leave {task}/A --back \"<why>\"`.\n\
             If neither fits, or a command of yours still works on it, end your turn: it ends then."
        )
    );
    assert_eq!(
        still(&BTreeSet::from([task.clone()]))?,
        Vec::<String>::new(),
        "a run"
    );

    let roster = Roster::of(desk.store())?;
    let member = roster.by_session("local_dev-row").ok_or("no member")?;
    let take = desk.store().load(&desk.task)?.row_takes["A"].at;
    let second = Duration::from_secs(1);
    for (asked, rows) in [(take - second, 1), (take + second, 0)] {
        let moves = Moves {
            asks: BTreeSet::from([OpenAsk {
                id: "M-0007".parse()?,
                at: asked,
                about: None,
            }]),
            ..Moves::default()
        };
        let still = desk.co("dev-row").standing_still(member, &roster, &moves)?;
        assert_eq!(
            still.len(),
            rows,
            "an ask of {asked}, the row taken at {take}"
        );
    }

    desk.linked_to(&desk.task, pr!(21))?;
    let mut co = desk.co("dev-row");
    let begun = co.open_row(&task, "A")?;
    co.row_of(&task, &pull(pr!(21)), Some(begun))?;
    assert_eq!(still(&none)?, Vec::<String>::new(), "its request is open");
    // A reviewer asks for changes, so there is something to write for it again.
    *desk.stages.0.borrow_mut() = Some(desk.told(true)?);
    assert_eq!(still(&none)?, Vec::<String>::new(), "its request is open");
    Ok(())
}

/// Break: name the row to a member put to rest, whose turn then goes on with it.
#[test]
fn a_row_of_a_member_at_rest_is_named_once_the_rest_ends() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-row", "developer", "claude")?;
    desk.plan(&[("A", "dev-row", "any", "open")])?;
    desk.co("dev-row").take(&desk.task.parse()?, "A")?;
    let standing =
        || -> Outcome<usize> { Ok(desk.standing("dev-row", &BTreeSet::new())?.len()) };
    let now = desk.store().now();
    let limits = StaffLimits::default();
    let roster = Roster::of(desk.store())?;
    desk.staff(roster.put_to_rest("dev-row", "local_lead", "a test", (now, &limits))?)?;
    assert_eq!(standing()?, 0);
    desk.staff(Roster::of(desk.store())?.call("dev-row", "local_lead", now)?)?;
    assert_eq!(standing()?, 1);
    Ok(())
}

/// Breaks: leave out a member whose only row has an open request, or count one without a row; or count a row that nobody
/// took as one in work.
#[test]
fn a_member_with_an_open_request_has_work_as_one_with_a_row_to_write() -> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-row", "dev-two", "dev-three"] {
        desk.hire(key, "developer", "claude")?;
    }
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("C", "dev-two", "any", "open"),
    ])?;
    let with_rows = || -> Outcome<Vec<String>> {
        let roster = Roster::of(desk.store())?;
        let sessions = desk.co("dev-row").with_rows(&roster)?;
        Ok(sessions.into_iter().collect())
    };
    assert_eq!(with_rows()?, ["local_dev-row", "local_dev-two"]);
    let in_work = || -> Outcome<Vec<String>> {
        let roster = Roster::of(desk.store())?;
        let hands = desk.co("dev-row").in_hand(&roster)?.into_iter();
        let busy = hands.filter(|(_, hand)| !hand.is_empty());
        Ok(busy.map(|(session, _)| session).collect())
    };
    assert_eq!(in_work()?, Vec::<String>::new(), "nobody took a row");
    let task: TaskId = desk.task.parse()?;
    let mut co = desk.co("dev-row");
    co.take(&task, "A")?;
    assert_eq!(in_work()?, ["local_dev-row"], "it writes its row");
    desk.linked_to(&desk.task, pr!(21))?;
    let begun = co.open_row(&task, "A")?;
    co.row_of(&task, &pull(pr!(21)), Some(begun))?;
    assert_eq!(
        desk.standing("dev-row", &BTreeSet::new())?.len(),
        0,
        "its request is open"
    );
    assert_eq!(with_rows()?, ["local_dev-row", "local_dev-two"]);
    assert_eq!(in_work()?, ["local_dev-row"], "its request is open");
    Ok(())
}

/// A taken row that its lead lets wait for a question is not asked about while that is open, and again once it is
/// answered. Break: read the board without the questions, and the answered row stays silent.
#[test]
fn a_taken_row_that_waits_for_a_question_stands_still_once_that_is_answered() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-row", "developer", "claude")?;
    let table = "| row | owner | after | state |\n|---|---|---|---|\n| A. the gate | dev-row | | open |\n";
    fs::write(desk.path("plan.md"), table)?;
    desk.co("dev-row").take(desk.id(), "A")?;
    let still = || {
        desk.standing("dev-row", &BTreeSet::new())
            .map(|rows| rows.len())
    };
    assert_eq!(still()?, 1, "it waits for nothing");
    let taken = desk.file("plan.md");
    let waits = taken.replace(") | | open |", ") | Q-0012 | open |");
    assert_ne!(waits, taken);
    fs::write(desk.path("plan.md"), waits)?;
    desk.questions
        .0
        .replace(Some(vec![question("Q-0012", unanswered())?]));
    assert_eq!(still()?, 0, "the question is open");
    desk.questions.0.replace(Some(vec![question(
        "Q-0012",
        Stands::Ended(LATER.parse()?),
    )?]));
    desk.questions.1.replace(vec![(
        "Q-0012".parse::<QuestionId>()?,
        Answer::Words("one file".to_owned()),
    )]);
    assert_eq!(still()?, 1, "it is answered");
    Ok(())
}

/// A taken row that its lead lets wait for a release is not asked about before that is out. Break: take a release that
/// nobody saw published for one that is out.
#[test]
fn a_taken_row_that_waits_for_a_release_stands_still_once_that_is_out() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-row", "developer", "claude")?;
    let table = "| row | owner | after | state |\n|---|---|---|---|\n| A. the gate | dev-row | | open |\n";
    fs::write(desk.path("plan.md"), table)?;
    desk.co("dev-row").take(desk.id(), "A")?;
    let release = "release:o/r@main-e5d23c5d";
    let taken = desk.file("plan.md");
    let waits = taken.replace(") | | open |", &format!(") | {release} | open |"));
    assert_ne!(waits, taken);
    fs::write(desk.path("plan.md"), waits)?;
    let still = || {
        desk.standing("dev-row", &BTreeSet::new())
            .map(|rows| rows.len())
    };
    assert_eq!(still()?, 0, "the release is not out");
    let published = Published {
        release: release.parse()?,
    };
    desk.write_as("dev-row", published)?;
    assert_eq!(still()?, 1, "it is out");
    Ok(())
}

/// Breaks: let an answer that reached its member count as unsaid; name a row again before
/// its hour is over, or never again.
#[test]
fn what_a_member_left_is_said_until_it_reached_the_member() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-row", "developer", "claude")?;
    desk.plan(&[("A", "dev-row", "any", "open")])?;
    desk.co("dev-row").take(&desk.task.parse()?, "A")?;
    let roster = Roster::of(desk.store())?;
    let member = roster.by_session("local_dev-row").ok_or("no member")?;
    let rest = AtRest {
        rows: desk.standing("dev-row", &BTreeSet::new())?,
        ..AtRest::default()
    };
    let (mut heard, now) = (Heard::default(), desk.store().now());

    assert_eq!(heard.new_to(member, rest.clone(), now), rest);
    let again = heard.new_to(member, rest.clone(), now);
    assert_eq!(again, rest, "it never reached the member");
    heard.reached(again.given(member).ok_or("nothing to give")?, now);
    assert_eq!(heard.new_to(member, rest.clone(), now), AtRest::default());
    let later = heard.new_to(member, rest.clone(), now + SignedDuration::from_mins(61));
    assert_eq!(later.rows, rest.rows);
    Ok(())
}
