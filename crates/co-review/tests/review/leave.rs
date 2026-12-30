//! `co leave`: a member lets go of a row it took, with how far it came and the question the row waits for; the row
//! reads free again, and nobody takes it before the answer.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    path::Path,
    time::Duration,
};

use co_core::{
    Assigned,
    Body,
    ChangeName,
    Decision,
    Left,
    PrLinked,
    PrRow,
    PrRowLeft,
    PrSettled,
    PrState,
    PushRef,
    QuestionId,
    Subject,
    System,
    TakeSaid,
    TaskId,
    Verdict,
};
use co_fixtures::{
    assert_alike,
    pr,
    store::git,
    tasks::{
        pull,
        verdict_of,
    },
};
use co_review::{
    at_rest::Moves,
    company::{
        CompanyError,
        Took,
    },
    leave::{
        HowFar,
        Leaving,
    },
    pr_row::RowOfPr,
    summary::SummaryOf,
    wanted::Wanted,
};
use co_store::{
    Row,
    raised::{
        Answer,
        Stands,
    },
    roster::{
        Change,
        Roster,
    },
    task::{
        HandedOver,
        Of,
        Task,
        Tasks as _,
    },
};
use jiff::Timestamp;

use crate::fixture::{
    Desk,
    HOLDS_TOKEN,
    LATER,
    Outcome,
    Refused,
    also,
    question,
    token,
    unanswered,
};

/// A plan with one row free for a developer.
const PLAN: &str = "| row | owner | state | points |\n|---|---|---|---|\n| A. the gate | free (developer) | open | 1 |\n| B. the door | free (developer) | open | 1 |\n";

/// How far a member came, each part said.
fn summary() -> HowFar {
    HowFar {
        done: "the reader, on branch reader".to_owned(),
        left: "the writer".to_owned(),
        tried: "one file a day".to_owned(),
        known: "the store locks".to_owned(),
        changes: "yes: one file; no: a file a task".to_owned(),
    }
}

/// The plan written, dev-9 and dev-10 standing developers, dev-9 holding row A and dev-10 row B.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    fs::write(desk.path("plan.md"), PLAN)?;
    desk.hire("dev-9", "developer", "claude")?;
    desk.hire("dev-10", "developer", "claude")?;
    let alone = Wanted {
        said: TakeSaid {
            alone: Some("the door is another's".to_owned()),
            ..TakeSaid::default()
        },
        ..Wanted::from("A")
    };
    desk.co("dev-9").take(desk.id(), alone)?;
    desk.co("dev-10").take(desk.id(), also("B"))?;
    Ok(desk)
}

/// The let-go of row A, waiting for Q-0012.
fn leaving() -> Outcome<Leaving> {
    Ok(Leaving::of(summary())?.waiting(&"Q-0012".parse()?))
}

/// A row let go reads what its take replaced, and its task keeps how far the member came. Breaks: write the take's
/// cell back unchanged, and the row stays dev-9's; drop the append, and the task keeps no summary.
#[test]
fn a_row_let_go_reads_free_again_and_keeps_its_summary() -> Outcome {
    let desk = desk()?;
    let (task, row) = desk.co("dev-9").leave(desk.id(), "A", leaving()?)?;
    assert_eq!(row.owner, "free (developer)");
    assert!(
        desk.file("plan.md")
            .contains("| A. the gate | free (developer) | open |")
    );
    let left = Left {
        name: "dev-9".to_owned(),
        row: "A".to_owned(),
        waits: vec!["Q-0012".to_owned()],
        branch: None,
        done: "the reader, on branch reader".to_owned(),
        left: "the writer".to_owned(),
        tried: "one file a day".to_owned(),
        known: "the store locks".to_owned(),
        changes: "yes: one file; no: a file a task".to_owned(),
        because: None,
        back: None,
        handed_on: BTreeMap::new().into(),
    };
    assert_alike!(task.row_lefts.get("A"), Some(&left));
    let last = task.events.last().map(|event| &event.body);
    assert_alike!(last, Some(&Body::from(left)));
    assert!(!task.row_takes.contains_key("A"), "the take ended");
    Ok(())
}

/// What a member says as it lets a row go is the row's newest summary; one that it gives back keeps the last. Breaks: leave
/// the older summary standing; or put the let-go of a row given back, which says nothing of the work, in its place.
#[test]
fn a_let_go_is_the_newest_summary_of_its_row() -> Outcome {
    let desk = desk()?;
    let read = |row: &str| SummaryOf::read(&**desk.store(), desk.id(), row);
    desk.co("dev-9").sum_up(desk.id(), "A", "Half of it.")?;
    desk.co("dev-10").sum_up(desk.id(), "B", "The hinge.")?;
    desk.co("dev-9").leave(desk.id(), "A", leaving()?)?;
    let back = Leaving::back("It needs a locksmith.".to_owned(), None)?;
    desk.co("dev-10").leave(desk.id(), "B", back)?;
    let let_go = read("A")?.to_string();
    let said = ":\nDone: the reader, on branch reader\nLeft: the writer\nTried and failed: one file a day\n\
                Known from the work: the store locks\nWhat each answer changes: yes: one file; no: a file a task";
    assert!(
        let_go.contains(", dev-9 at ") && let_go.ends_with(said),
        "{let_go}"
    );
    assert!(read("B")?.to_string().ends_with(":\nThe hinge."));
    Ok(())
}

/// A member that gave a row back held it all the same, so it vouches for no push of that row's branch. Break: ask the
/// row's present owner alone.
#[test]
fn a_member_that_gave_a_row_back_held_it() -> Outcome {
    let desk = desk()?;
    let (task, row) = desk.co("dev-9").leave(desk.id(), "A", leaving()?)?;
    let member = |name: &str| {
        let named = task.names.iter().find(|(_, named)| *named == name);
        named.map(|(member, _)| member.clone()).expect("a member")
    };
    assert!(task.has_held(&row, &member("dev-9")));
    assert!(!task.has_held(&row, &member("dev-10")));
    Ok(())
}

/// The daemon gives a row back by the take it read. Break: leave the take's moment unasked, and it frees a row whose
/// member took it anew meanwhile. Or record the last run's command with the credential in it.
#[test]
fn a_row_is_given_back_only_from_the_take_that_was_read() -> Outcome {
    let desk = desk()?;
    let taken = desk
        .store()
        .load(&desk.task)?
        .row_takes
        .get("A")
        .map(|take| take.at);
    let left = Left {
        name: "dev-9".to_owned(),
        row: "A".to_owned(),
        waits: Vec::new(),
        branch: None,
        done: "run 7 of `cargo test`: passed".to_owned(),
        left: String::new(),
        tried: String::new(),
        known: String::new(),
        changes: String::new(),
        because: Some("is off".to_owned()),
        back: None,
        handed_on: BTreeMap::new().into(),
    };
    let refused = desk
        .co("watcher")
        .take_back(desk.id(), None, left.clone())
        .refused();
    assert_eq!(
        refused,
        format!(
            "row A of {} was taken again or let go since it was read.",
            desk.id()
        )
    );
    let (task, row) = desk
        .co("watcher")
        .take_back(desk.id(), taken, left.clone())?;
    assert_eq!(row.owner, "free (developer)");
    assert_alike!(task.row_lefts.get("A"), Some(&left));

    desk.co("dev-9").take(desk.id(), "A")?;
    let taken = desk
        .store()
        .load(&desk.task)?
        .row_takes
        .get("A")
        .map(|take| take.at);
    let secret = Left {
        done: format!("run 8 of `cargo test --token {}`: passed", token()),
        ..left.clone()
    };
    let (task, row) = desk.co("watcher").take_back(desk.id(), taken, secret)?;
    assert_eq!(row.owner, "free (developer)");
    let kept = Left {
        done: "what `co` knows of it holds a credential".to_owned(),
        ..left
    };
    assert_alike!(task.row_lefts.get("A"), Some(&kept));
    Ok(())
}

/// Only the member whose take a cell names lets it go. Break: skip the cell's check, and dev-10 frees dev-9's row.
#[test]
fn a_row_another_member_took_is_not_let_go() -> Outcome {
    let desk = desk()?;
    assert_eq!(
        desk.co("dev-10")
            .leave(desk.id(), "A", leaving()?)
            .refused(),
        format!(
            "row A of {} is no row you took: its owner cell reads 'dev-9 (took; was free (developer))'.",
            desk.task
        )
    );
    assert!(
        !desk
            .co("dev-10")
            .may_leave(desk.id(), "A", &leaving()?)
            .refused()
            .is_empty()
    );
    assert!(
        desk.co("dev-9")
            .may_leave(desk.id(), "A", &leaving()?)
            .is_ok()
    );
    Ok(())
}

/// A let-go with a credential in any of its texts is refused before its question is asked, and the row stays taken.
/// Break: leave one text out of the check, and it goes into the record.
#[test]
fn a_let_go_that_holds_a_credential_is_refused() -> Outcome {
    let desk = desk()?;
    let texts: [fn(&mut HowFar) -> &mut String; 5] = [
        |far| &mut far.done,
        |far| &mut far.left,
        |far| &mut far.tried,
        |far| &mut far.known,
        |far| &mut far.changes,
    ];
    let summaries = texts.map(|text| {
        let mut far = summary();
        *text(&mut far) = token();
        Leaving::of(far)
    });
    for leaving in summaries.into_iter().chain([Leaving::back(token(), None)]) {
        let leaving = leaving?;
        let mut co = desk.co("dev-9");
        let asked = co.may_leave(desk.id(), "A", &leaving).refused();
        assert_eq!(asked, HOLDS_TOKEN);
        let left = co.leave(desk.id(), "A", leaving).refused();
        assert_eq!(left, HOLDS_TOKEN);
    }
    assert!(
        desk.file("plan.md")
            .contains("| A. the gate | dev-9 (took; was free (developer)) | open |")
    );
    Ok(())
}

/// A summary with a part left out is refused, naming each. Break: accept a blank part, and nothing is refused.
#[test]
fn a_summary_with_an_empty_part_is_refused() {
    let blank = HowFar {
        tried: " ".to_owned(),
        changes: String::new(),
        ..summary()
    };
    let refused = Leaving::of(blank)
        .map(|_| ())
        .map_err(|refusal| refusal.to_string());
    assert_eq!(
        refused,
        Err(
            "a row is let go with its summary, for the one who goes on with it; say --tried (what was tried and \
             failed), --changes (what each answer changes)."
                .to_owned()
        )
    );
}

/// A row let go waits for its question: no member takes it while it is open, the free rows list it once answered, and
/// who takes it then is busy. Breaks: skip the question's check in the take, and dev-10 takes the row while Q-0012 is
/// open; read the board without the questions, and the answered row is listed nowhere and dev-9, who takes it back, at
/// rest.
#[test]
fn a_take_waits_for_the_question_a_row_was_let_go_with() -> Outcome {
    let desk = desk()?;
    desk.co("dev-9").leave(desk.id(), "A", leaving()?)?;
    desk.questions
        .0
        .replace(Some(vec![question("Q-0012", unanswered())?]));
    assert_eq!(
        desk.co("dev-10").take(desk.id(), "A").refused(),
        format!(
            "row A of {} waits for `Q-0012` since dev-9 let it go: it is offered once that is answered.",
            desk.task
        )
    );
    let ended = Stands::Ended(LATER.parse()?);
    desk.questions
        .0
        .replace(Some(vec![question("Q-0012", ended)?]));
    desk.questions.1.replace(vec![(
        "Q-0012".parse::<QuestionId>()?,
        Answer::Words("one file".to_owned()),
    )]);
    let roster = Roster::of(desk.store())?;
    let co = desk.co("dev-9");
    let free = co
        .free_rows(co.standing(&roster)?, &Moves::default())?
        .to_string();
    assert!(free.contains("`co take T-0001 A`"), "{free}");
    let busy = || -> Outcome<bool> { Ok(desk.busy()?.contains("local_dev-9")) };
    assert!(!busy()?, "dev-9 holds no row");
    let Took { row, .. } = desk.co("dev-9").take(desk.id(), "A")?;
    assert_eq!(row.owner, "dev-9 (took; was free (developer))");
    assert!(busy()?, "dev-9 is at rest with the row it took back");
    Ok(())
}

/// Who parks a row for an answer stays with it for as long as the times say: no other row and no empty conversation, then
/// both. A row that was given back keeps nobody. Breaks: let a park free its member at once, or never.
#[test]
fn a_parked_row_keeps_its_member_for_a_while() -> Outcome {
    let start: Timestamp = LATER.parse()?;
    let taken = |leaving: Leaving, minutes: u64| -> Outcome<Result<String, String>> {
        let mut desk = desk()?;
        let plan = desk.file("plan.md");
        let third = "| C. the bell | free (developer) | open | 1 |\n";
        fs::write(desk.path("plan.md"), format!("{plan}{third}"))?;
        desk.go_to(start);
        desk.co("dev-9").leave(desk.id(), "A", leaving)?;
        desk.questions
            .0
            .replace(Some(vec![question("Q-0012", unanswered())?]));
        desk.go_to(start + Duration::from_secs(minutes * 60));
        let alone = Wanted {
            said: TakeSaid {
                alone: Some("the bell rings".to_owned()),
                ..TakeSaid::default()
            },
            ..Wanted::from("C")
        };
        let told = desk.co("dev-9").waits_end(&Roster::of(desk.store())?)?;
        let ends: Vec<Timestamp> = told.ends.into_iter().map(|(end, _)| end).collect();
        let took = desk.co("dev-9").take(desk.id(), alone);
        let stays = took
            .is_err()
            .then_some(start + Duration::from_secs(15 * 60));
        assert_eq!(ends, Vec::from_iter(stays), "after {minutes} minutes");
        Ok(took
            .map(|took| took.row.id().to_owned())
            .map_err(|refused| refused.to_string()))
    };
    let refused = taken(leaving()?, 14)?.expect_err("it stays with A");
    assert!(refused.contains("A in work"), "{refused}");
    assert_eq!(taken(leaving()?, 16)?, Ok("C".to_owned()));
    let back = Leaving::back("It needs a locksmith.".to_owned(), None)?;
    assert_eq!(taken(back, 1)?, Ok("C".to_owned()));
    Ok(())
}

/// A row let go for an answer, taken again and given back keeps its first member no more, nor does one that another member
/// let go for an answer since. Break: look past the last let-go, and dev-9 stays with row A in both and is refused row C in
/// the second.
#[test]
fn only_the_last_let_go_of_a_row_keeps_its_member() -> Outcome {
    let start: Timestamp = LATER.parse()?;
    for (then, last) in [
        (
            "dev-9",
            Leaving::back("It needs a locksmith.".to_owned(), None)?,
        ),
        ("dev-10", leaving()?),
    ] {
        let mut desk = desk()?;
        let plan = desk.file("plan.md");
        let third = "| C. the bell | free (developer) | open | 1 |\n";
        fs::write(desk.path("plan.md"), format!("{plan}{third}"))?;
        let alone = |row: &str| Wanted {
            said: TakeSaid {
                alone: Some("one at a time".to_owned()),
                ..TakeSaid::default()
            },
            ..Wanted::from(row)
        };
        let back = Leaving::back("Its door is another's.".to_owned(), None)?;
        desk.co("dev-10").leave(desk.id(), "B", back)?;
        desk.go_to(start);
        desk.co("dev-9").leave(desk.id(), "A", leaving()?)?;
        desk.questions.0.replace(Some(vec![question(
            "Q-0012",
            Stands::Ended(LATER.parse()?),
        )?]));
        desk.questions.1.replace(vec![(
            "Q-0012".parse::<QuestionId>()?,
            Answer::Words("one file".to_owned()),
        )]);
        desk.go_to(start + Duration::from_secs(60));
        desk.co(then).take(desk.id(), alone("A"))?;
        desk.go_to(start + Duration::from_secs(120));
        desk.co(then).leave(desk.id(), "A", last)?;
        desk.questions
            .0
            .replace(Some(vec![question("Q-0012", unanswered())?]));
        desk.go_to(start + Duration::from_secs(180));
        let told = desk.co("dev-9").waits_end(&Roster::of(desk.store())?)?;
        let stays = told.ends.iter().any(|(_, member)| member == "local_dev-9");
        assert!(!stays, "after {then}: {:?}", told.ends);
        let took = desk.co("dev-9").take(desk.id(), alone("C"));
        let took = took.map(|took| took.row.id().to_owned());
        assert_eq!(
            took.map_err(|refused| refused.to_string()),
            Ok("C".to_owned()),
            "after {then}"
        );
    }
    Ok(())
}

/// A parked row that the plan means for its member alone, whose cell then names no taker. Breaks: read from that cell
/// whether the member began it, and it takes another row at once, or reads that it should take the row that waits; or
/// count one that the owner's hold stops.
#[test]
fn a_parked_row_of_one_member_keeps_it_too() -> Outcome {
    let start: Timestamp = LATER.parse()?;
    let taken = |other: &str,
                 minutes: u64,
                 held: bool|
     -> Outcome<Result<String, String>> {
        let mut desk = Desk::open()?;
        let plan = format!(
            "| row | owner | state | points |\n|---|---|---|---|\n| A. the gate | only dev-9 | open | 1 |\n\
             | C. the bell | {other} | open | 1 |\n"
        );
        fs::write(desk.path("plan.md"), plan)?;
        desk.hire("dev-9", "developer", "claude")?;
        desk.go_to(start);
        let alone = |row: &str| Wanted {
            said: TakeSaid {
                alone: Some("one at a time".to_owned()),
                ..TakeSaid::default()
            },
            ..Wanted::from(row)
        };
        desk.co("dev-9").take(desk.id(), alone("A"))?;
        desk.co("dev-9").leave(desk.id(), "A", leaving()?)?;
        desk.questions
            .0
            .replace(Some(vec![question("Q-0012", unanswered())?]));
        if held {
            desk.staff(Change::Held {
                at: LATER.parse()?,
                entry: "W-0001".to_owned(),
                words: "stop all but C".to_owned(),
                except: [format!("{}/C", desk.task)].into(),
            })?;
        }
        desk.go_to(start + Duration::from_secs(minutes * 60));
        let took = desk.co("dev-9").take(desk.id(), alone("C"));
        Ok(took
            .map(|took| took.row.id().to_owned())
            .map_err(|refused| refused.to_string()))
    };
    for other in ["only dev-9", "free (developer)"] {
        let refused = taken(other, 1, false)?.expect_err("it stays with A");
        assert!(refused.contains("A in work"), "{other}: {refused}");
        assert_eq!(taken(other, 16, false)?, Ok("C".to_owned()), "{other}");
        assert_eq!(taken(other, 1, true)?, Ok("C".to_owned()), "{other}, held");
    }
    Ok(())
}

/// A take of `row` alone, beside whatever its member has in work.
fn one(row: &str) -> Wanted {
    Wanted {
        said: TakeSaid {
            alone: Some("one at a time".to_owned()),
            mend: Some("the bell".to_owned()),
            ..TakeSaid::default()
        },
        ..Wanted::from(row)
    }
}

/// A request of dev-9's for the rows A and D of `owner`, D after A, which its reviewers send back; dev-9 has row C in work
/// too where `next` says so.
fn sent_back(owner: &str, next: bool) -> Outcome<(Desk, HandedOver)> {
    sent_back_for(&["A", "D"], owner, next)
}

/// The same of a request for `rows`, each after the one before it.
fn sent_back_for(rows: &[&str], owner: &str, next: bool) -> Outcome<(Desk, HandedOver)> {
    let desk = Desk::open()?;
    let mut plan =
        "| row | owner | after | feature | state | points |\n|---|---|---|---|---|---|\n\
                    | C. the bell | free (developer) |  | Bell | open | 1 |\n"
            .to_owned();
    let mut after = "";
    for &row in rows {
        plan += &format!("| {row}. the gate | {owner} | {after} | Gate | open | 1 |\n");
        after = row;
    }
    fs::write(desk.path("plan.md"), plan)?;
    desk.hire("dev-9", "developer", "claude")?;
    desk.hire("dev-10", "developer", "claude")?;
    for &row in rows {
        desk.co("dev-9").take(desk.id(), one(row))?;
    }
    let url = pull(pr!(21));
    let link = PrLinked {
        url: url.clone().into(),
        author: String::new(),
    };
    desk.write_to(&desk.task, "dev-9", link)?;
    let [first, beside @ ..] = rows else {
        return Err("a request is for a row".into());
    };
    let named = PrRow {
        url: url.into(),
        row: (*first).to_owned(),
        beside: beside.iter().map(|&row| row.to_owned()).collect(),
    };
    desk.write_to(&desk.task, "dev-9", named)?;
    if next {
        desk.co("dev-9").take(desk.id(), one("C"))?;
    }
    let change = ChangeName::from(pull(pr!(21)));
    let handed = desk
        .co("dev-9")
        .hand_over(desk.id(), &change, "answer the changes")?;
    Ok((desk, handed))
}

/// Breaks: hand a request on while it is its author's only piece, and nobody mends it who knows it; give it with one of its
/// rows alone, or refuse the one that waits for the other; leave it with its author, who then answers for what another one
/// pushes; or hand on a row that is one member's alone.
#[test]
fn a_request_sent_back_goes_to_whoever_is_free() -> Outcome {
    let free = "free (developer)";
    assert_eq!(sent_back(free, false)?.1, HandedOver::Stays);
    assert_eq!(sent_back("only dev-9", true)?.1, HandedOver::Stays);

    let (desk, handed) = sent_back("dev-9", true)?;
    assert_eq!(handed, HandedOver::Now);
    let change = ChangeName::from(pull(pr!(21)));
    let again = desk.co("dev-9").hand_over(desk.id(), &change, "the same")?;
    assert_eq!(again, HandedOver::Before);
    let took = desk.co("dev-10").take(desk.id(), "A")?;
    let along: Vec<&str> = took.joined.iter().map(Row::id).collect();
    assert_eq!((took.row.id(), along), ("A", vec!["D"]));
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.self_reviewer(&change), Some("local_dev-10"));
    let rows: BTreeSet<&str> = task
        .rows_of(&change, Of::Any)
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(rows, ["A", "D"].into());
    assert_eq!(task.row_lefts["A"].left, "answer the changes");
    Ok(())
}

/// Breaks: let a member link a request that goes with two rows, and it takes one of them alone; or let the link of another
/// request take one of the two.
#[test]
fn a_link_takes_no_row_out_of_a_request_sent_back() -> Outcome {
    let (desk, handed) = sent_back("dev-9", true)?;
    assert_eq!(handed, HandedOver::Now);
    let assigned = Assigned {
        role: "developer".to_owned(),
        member: "local_dev-10".to_owned(),
        name: "dev-10".to_owned(),
        repo: None,
        reviews: String::new(),
    };
    desk.write_to(&desk.task, "manager", assigned)?;
    // Either row brings the other.
    let takes = ["A", "D"].map(|row| format!("`co take {} {row}`", desk.id()));
    let names_take = |why: &str| takes.iter().any(|take| why.contains(take));
    for member in ["dev-9", "dev-10"] {
        let refused = desk
            .co(member)
            .may_link(&desk.task, &pull(pr!(21)))
            .refused();
        assert!(names_take(&refused), "{member}: {refused}");
    }

    let other = pull(pr!(22));
    let link = PrLinked {
        url: other.clone().into(),
        author: String::new(),
    };
    desk.write_to(&desk.task, "dev-10", link)?;
    let mut co = desk.co("dev-10");
    let row = co.open_row(desk.id(), "A")?;
    let RowOfPr::Untaken(_, why) = co.row_of(desk.id(), &other, Some(row))? else {
        return Err("the link took A out of the request".into());
    };
    assert!(names_take(&why.to_string()), "{why}");
    let task = desk.store().load(&desk.task)?;
    assert!(task.is_let_go(&ChangeName::from(pull(pr!(21)))));
    Ok(())
}

/// Breaks: name a row that has ended in the refusal, whose take is refused; or refuse the link where one row is left, which
/// a link gives whole.
#[test]
fn a_link_of_a_request_sent_back_counts_its_open_rows_alone() -> Outcome {
    let (desk, handed) = sent_back_for(&["A", "D", "E"], "dev-9", true)?;
    assert_eq!(handed, HandedOver::Now);
    let assigned = Assigned {
        role: "developer".to_owned(),
        member: "local_dev-10".to_owned(),
        name: "dev-10".to_owned(),
        repo: None,
        reviews: String::new(),
    };
    desk.write_to(&desk.task, "manager", assigned)?;
    let end = |row: &str| -> Outcome {
        let plan = fs::read_to_string(desk.path("plan.md"))?;
        let begins = format!("| {row}. ");
        let lines = plan.lines().map(|line| match line.starts_with(&begins) {
            true => line.replace("| open |", "| done |") + "\n",
            false => line.to_owned() + "\n",
        });
        Ok(fs::write(desk.path("plan.md"), lines.collect::<String>())?)
    };
    let request = pull(pr!(21));

    // The request holds them as D, E, A.
    end("D")?;
    let refused = desk.co("dev-10").may_link(&desk.task, &request).refused();
    let take = format!(
        "its rows E, A to whoever takes them: `co take {} E`",
        desk.id()
    );
    assert!(refused.contains(&take), "{refused}");

    end("E")?;
    desk.co("dev-10").may_link(&desk.task, &request)?;
    let link = PrLinked {
        url: request.clone().into(),
        author: String::new(),
    };
    desk.write_to(&desk.task, "dev-10", link)?;
    let mut co = desk.co("dev-10");
    let row = co.open_row(desk.id(), "A")?;
    let RowOfPr::Taken(took) = co.row_of(desk.id(), &request, Some(row))? else {
        return Err("the link took no row".into());
    };
    assert_eq!(took.row.id(), "A");
    Ok(())
}

/// Break: let what was handed on once count as let go after its author took it again, and nobody hears of the next
/// `changes`.
#[test]
fn a_request_that_its_author_takes_again_is_theirs() -> Outcome {
    let (desk, handed) = sent_back("dev-9", true)?;
    assert_eq!(handed, HandedOver::Now);
    let change = ChangeName::from(pull(pr!(21)));
    assert!(desk.store().load(&desk.task)?.is_let_go(&change));
    desk.co("dev-9").take(desk.id(), one("A"))?;
    assert!(!desk.store().load(&desk.task)?.is_let_go(&change));
    let again = desk.co("dev-9").hand_over(desk.id(), &change, "the next")?;
    assert_eq!(again, HandedOver::Now);
    Ok(())
}

/// Break: give the other rows of a request without asking what stops them, and a take of A gives D past the hold.
#[test]
fn no_row_goes_along_past_a_hold() -> Outcome {
    let (desk, handed) = sent_back("dev-9", true)?;
    assert_eq!(handed, HandedOver::Now);
    desk.staff(Change::Held {
        at: "2026-12-17T10:00:00+00:00".parse()?,
        entry: "P-1".to_owned(),
        words: "stop all but A".to_owned(),
        except: [format!("{}/A", desk.id())].into(),
    })?;
    let refused = desk.co("dev-10").take(desk.id(), "A").refused();
    assert!(refused.starts_with("held by"), "{refused}");
    let task = desk.store().load(&desk.task)?;
    assert!(!task.row_takes.contains_key("A"), "neither row is taken");
    Ok(())
}

/// A let-go's question taken back ends the wait: nobody else can take its name out of the log. Break: keep a let-go's
/// need that was taken back as it stands, and dev-10's take is refused for ever.
#[test]
fn a_question_taken_back_frees_the_row() -> Outcome {
    let desk = desk()?;
    desk.co("dev-9").leave(desk.id(), "A", leaving()?)?;
    desk.questions.0.replace(Some(vec![question(
        "Q-0012",
        Stands::Ended(LATER.parse()?),
    )?]));
    desk.questions
        .1
        .replace(vec![("Q-0012".parse::<QuestionId>()?, Answer::TakenBack)]);
    let Took { row, .. } = desk.co("dev-10").take(desk.id(), also("A"))?;
    assert_eq!(row.owner, "dev-10 (took; was free (developer))");
    Ok(())
}

/// A row let go with its request open is ready once its question is answered: the next member goes on in that request.
/// Break: count the open request of a row let go and not taken since, and the row is in review with nobody on it.
#[test]
fn a_row_let_go_with_an_open_request_is_taken_once_answered() -> Outcome {
    let desk = desk()?;
    let url = pull(pr!(21));
    let link = PrLinked {
        url: url.clone().into(),
        author: String::new(),
    };
    desk.write_to(&desk.task, "dev-9", link)?;
    desk.write_to(
        &desk.task,
        "dev-9",
        PrRow {
            url: url.into(),
            row: "A".into(),
            beside: Vec::new(),
        },
    )?;
    desk.co("dev-9").leave(desk.id(), "A", leaving()?)?;
    desk.questions.0.replace(Some(vec![question(
        "Q-0012",
        Stands::Ended(LATER.parse()?),
    )?]));
    let words = Answer::Words("the new one".to_owned());
    desk.questions
        .1
        .replace(vec![("Q-0012".parse::<QuestionId>()?, words)]);
    desk.hire("dev-11", "developer", "claude")?;
    let roster = Roster::of(desk.store())?;
    let co = desk.co("dev-11");
    let free = co
        .free_rows(co.standing(&roster)?, &Moves::default())?
        .to_string();
    assert!(
        free.contains(&format!("`co take {} A`", desk.task)),
        "{free}"
    );
    let Took { row, .. } = desk.co("dev-11").take(desk.id(), "A")?;
    assert_eq!(row.owner, "dev-11 (took; was free (developer))");
    Ok(())
}

/// A link that names the row takes it as a take does, so it too waits for the question the row was let go with: the
/// link stands, the row stays free.
/// Break: run the let-go's check only for a take, and dev-10's link takes row A while Q-0012 is open.
#[test]
fn a_link_waits_for_the_question_a_row_was_let_go_with() -> Outcome {
    let desk = desk()?;
    desk.co("dev-9").leave(desk.id(), "A", leaving()?)?;
    desk.questions
        .0
        .replace(Some(vec![question("Q-0012", unanswered())?]));
    desk.write_to(
        &desk.task,
        "dev-10",
        PrLinked {
            url: pull(pr!(21)).into(),
            author: String::new(),
        },
    )?;
    let mut co = desk.co("dev-10");
    let row = co.open_row(desk.id(), "A")?;
    let RowOfPr::Untaken(id, why) = co.row_of(desk.id(), &pull(pr!(21)), Some(row))?
    else {
        return Err("dev-10's link took row A while Q-0012 is open".into());
    };
    assert_eq!(
        (id.as_str(), why.to_string()),
        (
            "A",
            format!(
                "row A of {} waits for `Q-0012` since dev-9 let it go: it is offered once that is answered.",
                desk.task
            )
        )
    );
    Ok(())
}

/// Breaks: keep the row in the request; take the only row out of one; or take one out of a request that merged.
#[test]
fn a_row_let_go_leaves_the_open_request_that_is_for_others_too() -> Outcome {
    let desk = desk()?;
    let [shared, merged] = [pr!(31), pr!(32)].map(pull);
    for url in [&shared, &merged] {
        let link = PrLinked {
            url: url.clone().into(),
            author: String::new(),
        };
        desk.write_to(&desk.task, "dev-9", link)?;
        let named = PrRow {
            url: url.clone().into(),
            row: "B".into(),
            beside: vec!["A".into()],
        };
        desk.write_to(&desk.task, "dev-9", named)?;
    }
    let state = PrState::Merged;
    desk.write_as(
        "manager",
        PrSettled {
            url: merged.clone().into(),
            state,
        },
    )?;
    let let_go = || -> Outcome<Task> {
        Ok(desk
            .co("dev-9")
            .leave(desk.id(), "A", Leaving::of(summary())?)?
            .0)
    };
    let task = let_go()?;
    assert_eq!(
        (
            task.rows_of(&shared, Of::Any),
            task.rows_of(&merged, Of::Any)
        ),
        (
            ["B".to_owned()].as_slice(),
            ["A".to_owned(), "B".to_owned()].as_slice()
        )
    );
    let alone = PrRow {
        url: shared.clone().into(),
        row: "A".into(),
        beside: Vec::new(),
    };
    let gone = PrRowLeft {
        url: shared.clone().into(),
        row: "B".into(),
    };
    desk.write_to(&desk.task, "dev-9", alone)?;
    desk.write_to(&desk.task, "dev-9", gone)?;
    desk.co("dev-9").take(desk.id(), "A")?;
    assert_eq!(
        let_go()?.rows_of(&shared, Of::Any),
        ["A"],
        "it stays the row's request for the next taker"
    );
    Ok(())
}

/// Without the held row the request would merge with that row's work in it. Breaks: let it go; or refuse a row that the
/// stop leaves out.
#[test]
fn a_row_the_stop_holds_stays_in_the_request_it_shares() -> Outcome {
    for (except, goes) in [("A", true), ("B", false)] {
        let desk = desk()?;
        let url = pull(pr!(31));
        let link = PrLinked {
            url: url.clone().into(),
            author: String::new(),
        };
        desk.write_to(&desk.task, "dev-9", link)?;
        let named = PrRow {
            url: url.clone().into(),
            row: "B".into(),
            beside: vec!["A".into()],
        };
        desk.write_to(&desk.task, "dev-9", named)?;
        desk.staff(Change::Held {
            at: "2026-12-17T10:00:00+00:00".parse()?,
            entry: "P-1".to_owned(),
            words: "stop all but one".to_owned(),
            except: [format!("{}/{except}", desk.task)].into(),
        })?;
        let before = desk.file("plan.md");
        let left = desk
            .co("dev-9")
            .leave(desk.id(), "A", Leaving::of(summary())?);
        assert_eq!(left.is_ok(), goes, "but for {except}");
        assert_eq!(desk.file("plan.md") != before, goes);
        if let Err(why) = left {
            let why = why.to_string();
            let says = format!(
                "{url} stays for row A of {}, since all work is held by",
                desk.task
            );
            assert!(why.starts_with(&says), "{why}");
        }
    }
    Ok(())
}

/// A clone with a change or a commit no remote has is no place to let a row go from, nor one on no branch of origin at its
/// commit, nor a folder in no clone; a pushed one names its branch as origin names it. Breaks: skip the status, the log
/// against the remotes, the branch, or whether origin's branch is at the commit, and the let-go goes on; or take the default
/// branch, or one of a clone that does not know it, for the work.
#[test]
fn a_let_go_names_the_pushed_branch_and_refuses_unpushed_work() -> Outcome {
    let folder = tempfile::tempdir()?;
    let (remote, clone) = (folder.path().join("remote"), folder.path().join("clone"));
    git(
        folder.path(),
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            &remote.to_string_lossy(),
        ],
    );
    git(
        folder.path(),
        &[
            "clone",
            "-q",
            &remote.to_string_lossy(),
            &clone.to_string_lossy(),
        ],
    );
    git(
        &clone,
        &["remote", "set-url", "origin", "https://github.com/o/r.git"],
    );
    git(
        &clone,
        &["remote", "add", "kept", &remote.to_string_lossy()],
    );
    let origins = ["symbolic-ref", "refs/remotes/origin/HEAD"];
    git(
        &clone,
        &[&origins[..], &["refs/remotes/origin/main"]].concat(),
    );
    git(&clone, &["checkout", "-q", "-b", "reader"]);
    fs::write(clone.join("a reader.rs"), "fn read() {}\n")?;
    let changed = Leaving::of(summary())?
        .from_clone(&clone, &System::default())
        .map(|_| ());
    let changed = changed.map_err(|refusal| refusal.to_string());
    assert_eq!(
        changed,
        Err(format!(
            "{} holds changes nobody else can read (?? a reader.rs); commit and push them, then let the row go.",
            clone.display()
        ))
    );
    git(&clone, &["add", "a reader.rs"]);
    git(
        &clone,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "the reader",
        ],
    );
    let unpushed = Leaving::of(summary())?
        .from_clone(&clone, &System::default())
        .map(|_| ());
    let unpushed = unpushed.map_err(|refusal| refusal.to_string());
    let newest = git(&clone, &["log", "--format=%h", "-1"]);
    assert_eq!(
        unpushed,
        Err(format!(
            "{} holds commits no remote has, the newest {} the reader; push them, then let the row go.",
            clone.display(),
            newest.trim()
        ))
    );
    git(&clone, &["push", "-q", "kept", "reader"]);
    git(&clone, &["checkout", "-q", "--detach"]);
    let detached = Leaving::of(summary())?
        .from_clone(&clone, &System::default())
        .map(|_| ());
    assert_eq!(
        detached.map_err(|refusal| refusal.to_string()),
        Err(format!(
            "{} stands on no branch of an origin GitHub holds; check out the pushed branch of the work.",
            clone.display()
        ))
    );
    git(&clone, &["checkout", "-q", "reader"]);
    let not_origins = |clone: &Path| -> Outcome<Result<(), String>> {
        let leaving = Leaving::of(summary())?.from_clone(clone, &System::default());
        Ok(leaving.map(|_| ()).map_err(|refusal| refusal.to_string()))
    };
    let refused = Err(format!(
        "{} stands on no branch of an origin GitHub holds; check out the pushed branch of the work.",
        clone.display()
    ));
    assert_eq!(
        not_origins(&clone)?,
        refused,
        "pushed to another remote alone"
    );
    git(&clone, &["update-ref", "refs/remotes/origin/work", "HEAD"]);
    git(
        &clone,
        &["branch", "-q", "--set-upstream-to", "origin/work"],
    );
    fs::write(clone.join("writer.rs"), "fn write() {}\n")?;
    git(&clone, &["add", "writer.rs"]);
    git(
        &clone,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "the writer",
        ],
    );
    git(&clone, &["push", "-q", "kept", "reader"]);
    assert_eq!(not_origins(&clone)?, refused, "origin's branch is behind");
    // A new branch that follows the default one, whatever that is called.
    git(&clone, &["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    git(
        &clone,
        &["branch", "-q", "--set-upstream-to", "origin/trunk"],
    );
    git(&clone, &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"]);
    assert_eq!(
        not_origins(&clone)?,
        Err("this clone of o/r does not know the default branch of its origin: `git remote set-head origin -a` asks for it".to_owned())
    );
    git(
        &clone,
        &[&origins[..], &["refs/remotes/origin/trunk"]].concat(),
    );
    assert_eq!(
        not_origins(&clone)?,
        refused,
        "the default branch is no work"
    );
    git(
        &clone,
        &["update-ref", "refs/remotes/origin/reader", "HEAD"],
    );
    git(&clone, &["branch", "-q", "--unset-upstream"]);
    let by_name = Leaving::of(summary())?.from_clone(&clone, &System::default())?;
    let first = desk()?;
    let (task, _) = first.co("dev-9").leave(first.id(), "A", by_name)?;
    let named = |branch: &str| -> Outcome<PushRef> {
        Ok(PushRef {
            repo: "o/r".parse()?,
            branch: branch.to_owned(),
        })
    };
    let left = |task: &Task| task.row_lefts.get("A").and_then(|left| left.branch.clone());
    assert_eq!(left(&task), Some(named("reader")?), "it follows none");
    git(&clone, &["update-ref", "refs/remotes/origin/work", "HEAD"]);
    git(
        &clone,
        &["branch", "-q", "--set-upstream-to", "origin/work"],
    );
    let pushed = Leaving::of(summary())?.from_clone(&clone, &System::default())?;
    let desk = desk()?;
    let (task, _) = desk.co("dev-9").leave(desk.id(), "A", pushed)?;
    assert_eq!(left(&task), Some(named("work")?));
    let nowhere = tempfile::tempdir()?;
    let none = Leaving::of(summary())?
        .from_clone(nowhere.path(), &System::default())
        .map(|_| ());
    assert_eq!(
        none.map_err(|refusal| refusal.to_string()),
        Err(format!(
            "{} is in no clone; name the clone of the work with --clone, or say --no-clone for work without one.",
            nowhere.path().display()
        ))
    );
    Ok(())
}

/// A row that names a question of another open task is taken once that question is answered. Break: ask only for the
/// tasks that name a question, and the row reads `Q-0099` as asked in no open task.
#[test]
fn a_row_waits_for_a_question_of_another_task() -> Outcome {
    let desk = Desk::open()?;
    let another: TaskId = desk.open_task("Another")?.parse()?;
    desk.questions
        .2
        .replace(BTreeMap::from([("Q-0099".parse::<QuestionId>()?, another)]));
    let plan = "| row | owner | after | state | points |\n|---|---|---|---|---|\n| A. the gate | free (developer) | Q-0099 | open | 1 |\n";
    fs::write(desk.path("plan.md"), plan)?;
    desk.hire("dev-9", "developer", "claude")?;
    let ended = Stands::Ended(LATER.parse()?);
    desk.questions
        .0
        .replace(Some(vec![question("Q-0099", ended)?]));
    let words = Answer::Words("yes".to_owned());
    desk.questions
        .1
        .replace(vec![("Q-0099".parse::<QuestionId>()?, words)]);
    desk.co("dev-9").take(desk.id(), "A")?;
    Ok(())
}

/// Breaks: leave the row with its member, or take it from the log why; let an open request go on with nobody; hand on one
/// that is for another row of the member too; take a name that is no other member's, or one for no request; leave the request with
/// the member that gave the row back once another took it; or take that member's review of it.
#[test]
fn a_row_given_back_keeps_why_and_who_goes_on_with_its_request() -> Outcome {
    let desk = desk()?;
    let back = |goes_on: Option<&str>| {
        Leaving::back(
            "The door comes first.".to_owned(),
            goes_on.map(str::to_owned),
        )
    };
    let give = |goes_on| -> Outcome<Result<(Task, Row), CompanyError>> {
        Ok(desk.co("dev-9").leave(desk.id(), "A", back(goes_on)?))
    };
    assert!(Leaving::back(" ".to_owned(), None).is_err(), "no reason");
    let none = give(Some("dev-10"))?.refused();
    assert!(
        none.contains("no open request of yours is for row A"),
        "{none}"
    );
    let (task, row) = give(None)??;
    assert_eq!(row.owner, "free (developer)");
    let kept = |task: &Task| -> Outcome<(Option<String>, BTreeMap<ChangeName, String>)> {
        let left = task.row_lefts.get("A").ok_or("no let-go")?;
        let handed_on = left
            .handed_on
            .of(task)
            .map(|(request, name)| (request.first().into_owned(), name.to_owned()));
        Ok((left.back.clone(), handed_on.collect()))
    };
    let why = Some("The door comes first.".to_owned());
    assert_eq!(kept(&task)?, (why.clone(), BTreeMap::new()));

    desk.co("dev-9").take(desk.id(), "A")?;
    let url = pull(pr!(31));
    let link = PrLinked {
        url: url.clone().into(),
        author: String::new(),
    };
    desk.write_to(&desk.task, "dev-9", link)?;
    let shared = PrRow {
        url: url.clone().into(),
        row: "B".into(),
        beside: vec!["A".into()],
    };
    desk.write_to(&desk.task, "dev-9", shared)?;
    let none = give(Some("dev-10"))?.refused();
    assert!(
        none.contains("no open request of yours is for row A"),
        "{none}"
    );
    let (task, _) = give(None)??;
    assert_eq!(kept(&task)?, (why.clone(), BTreeMap::new()));
    assert_eq!(
        task.rows_of(&url, Of::Any),
        ["B"],
        "it goes on for the other row"
    );

    desk.co("dev-9").take(desk.id(), "A")?;
    let named = PrRow {
        url: url.clone().into(),
        row: "A".into(),
        beside: Vec::new(),
    };
    desk.write_to(&desk.task, "dev-9", named)?;
    let open = give(None)?.refused();
    assert!(
        open.contains(&format!("your request {url} for row A is open")),
        "{open}"
    );
    let own = give(Some("dev-9"))?.refused();
    assert!(own.contains("another member than you"), "{own}");
    let stranger = give(Some("dev-99"))?.refused();
    assert!(
        stranger.contains("dev-99 is no member of the staff"),
        "{stranger}"
    );
    desk.hire("arch-1", "architect", "claude")?;
    let other = give(Some("arch-1"))?.refused();
    assert!(
        other.contains("`co take` does not give them row A"),
        "{other}"
    );
    let verdict = || Verdict {
        subject: Subject::from(&url).into(),
        ..verdict_of("developer", Decision::Approve)
    };
    for member in ["dev-11", "dev-12"] {
        desk.hire(member, "developer", "claude")?;
    }
    for member in ["dev-9", "dev-11"] {
        desk.write_to(&desk.task, member, verdict())?;
    }
    let reviewer = give(Some("dev-11"))?.refused();
    assert!(
        reviewer.contains("dev-11 reviewed your request"),
        "{reviewer}"
    );
    let (task, _) = give(Some("dev-12"))??;
    assert_eq!(
        kept(&task)?,
        (
            why,
            BTreeMap::from([(url.clone().into(), "dev-12".to_owned())])
        )
    );
    assert!(task.self_reviewed(&url), "its author read it");

    let task = desk.co("dev-12").take(desk.id(), "A")?.task;
    assert_eq!(task.self_reviewer(&url), Some("local_dev-12"));
    assert_eq!(task.rows_of(&url, Of::Any), ["A"]);
    assert!(!task.self_reviewed(&url), "the new author has not read it");
    assert!(
        task.has_written(&url, "local_dev-9"),
        "it let another go on"
    );
    assert!(!task.has_written(&url, "local_dev-11"), "it only read");
    Ok(())
}

/// Breaks: leave the request with the member that gave the row back once another than the named one takes it; give the row
/// to one that reviewed the request; or offer it to that one.
#[test]
fn a_request_goes_to_whoever_takes_its_row() -> Outcome {
    let desk = desk()?;
    let url = pull(pr!(31));
    let link = PrLinked {
        url: url.clone().into(),
        author: String::new(),
    };
    let named = PrRow {
        url: url.clone().into(),
        row: "A".into(),
        beside: Vec::new(),
    };
    desk.write_to(&desk.task, "dev-9", link)?;
    desk.write_to(&desk.task, "dev-9", named)?;
    for member in ["dev-11", "dev-12"] {
        desk.hire(member, "developer", "claude")?;
    }
    let verdict = || Verdict {
        subject: Subject::from(&url).into(),
        ..verdict_of("developer", Decision::Approve)
    };
    for member in ["dev-9", "dev-11"] {
        desk.write_to(&desk.task, member, verdict())?;
    }
    let back =
        |to: &str| Leaving::back("The door comes first.".to_owned(), Some(to.to_owned()));
    desk.co("dev-9").leave(desk.id(), "A", back("dev-10")?)?;
    let reviewer = desk.co("dev-11").take(desk.id(), "A").refused();
    let why = format!("you reviewed {url}, which goes with row A of {}", desk.task);
    assert!(reviewer.contains(&why), "{reviewer}");
    let task = desk.co("dev-12").take(desk.id(), "A")?.task;
    assert_eq!(task.self_reviewer(&url), Some("local_dev-12"));
    assert_eq!(task.rows_of(&url, Of::Any), ["A"]);
    desk.co("dev-12").leave(desk.id(), "A", back("dev-10")?)?;
    let task = desk.co("dev-9").take(desk.id(), "A")?.task;
    assert_eq!(
        task.self_reviewer(&url),
        Some("local_dev-9"),
        "its first author again"
    );
    Ok(())
}

/// Breaks: write the member's own name back, and nobody else hears of the row; or free a row that the plan gives that
/// member alone.
#[test]
fn a_row_meant_for_its_member_is_free_for_its_role_once_given_back() -> Outcome {
    let desk = desk()?;
    let rows =
        "| C. the bell | dev-9 | open | 1 |\n| D. the roof | only dev-9 | open | 1 |\n";
    let plan = desk.file("plan.md");
    fs::write(desk.path("plan.md"), format!("{plan}{rows}"))?;
    let back = || Leaving::back("The door comes first.".to_owned(), None);
    desk.co("dev-9").take(desk.id(), also("C"))?;
    let (_, row) = desk.co("dev-9").leave(desk.id(), "C", back()?)?;
    assert_eq!(row.owner, "free (developer)");
    let mut roof = also("D");
    roof.said.alone = Some("the bell was given back".to_owned());
    desk.co("dev-9").take(desk.id(), roof)?;
    let alone = desk.co("dev-9").leave(desk.id(), "D", back()?).refused();
    assert!(alone.contains("row D of"), "{alone}");
    assert!(alone.contains("is yours alone"), "{alone}");
    Ok(())
}
