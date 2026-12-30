//! Whose memory still holds a row they ended, until they begin an empty conversation.

use std::{
    collections::BTreeMap,
    fs,
    num::NonZeroU8,
    time::Duration,
};

use co_core::{
    At,
    Build,
    Decision,
    Every,
    Finished,
    ForWhom,
    Found,
    Left,
    LookEnded,
    MANAGER,
    PrRow,
    PrSettled,
    PrState,
    PushRef,
    TEAM_LEAD,
    TakeSaid,
    Taken,
    TaskId,
    Verdict,
};
use co_fixtures::tasks::{
    REPO,
    commit_id,
    linked,
    pull,
    step,
    subject,
    verdict_of,
};
use co_ledger::gripes::Minutes;
use co_messages::messages::left_open::{
    LeftOpen,
    Owed,
};
use co_review::{
    allowance::Bounds,
    at_rest::{
        Moves,
        OpenQuestion,
    },
    fresh::{
        Due,
        EndedRow,
        FreshStart,
        OpenRow,
        Over,
        Tells,
    },
    next_piece::PieceAsk::Ended,
    summary::SummaryOf,
    wanted::Wanted,
};
use co_store::{
    Next,
    fresh_reviews::{
        Cache,
        FreshLeads,
        FreshRest,
        FreshReviews,
        LastCall,
    },
    raised::Stands,
    roster::{
        Began,
        Change,
        Roster,
    },
    task::Step,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::fixture::{
    Desk,
    LATER,
    Outcome,
    Refused as _,
    question,
};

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
    pub(crate) fn begins(
        &self,
        key: &str,
        conversation: &str,
        at: &str,
        empty: bool,
    ) -> Outcome {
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
            met: Vec::new(),
            beside: None,
        };
        self.write_as(key, finished)?;
        Ok(())
    }

    /// `key` judges the request `number` of the shop at the commit of `letter`s.
    fn judges(&self, key: &str, number: u32, letter: &str) -> Outcome {
        self.write_as(
            key,
            Verdict {
                subject: subject(&format!("https://github.com/acme/shop/pull/{number}"))
                    .into(),
                sha: Some(commit_id(&letter.repeat(40))),
                ..verdict_of("developer", Decision::Approve)
            },
        )
    }

    /// The members whose conversation is over where `reviews` end one too, by session.
    fn due(&self, reviews: Option<&FreshReviews>) -> Outcome<BTreeMap<String, Due>> {
        let (co, roster) = (self.co("dev-row"), Roster::of(self.store())?);
        let fresh = FreshStart {
            served: &co.config.routing.fresh_start,
            roster: &roster,
            reviews,
        };
        let tells = Tells {
            questions: &self.questions,
            stages: &&self.stages,
            moves: &&self.moves,
        };
        let bounds = Bounds {
            allowance: 8,
            stuck: Minutes(15),
        };
        Ok(fresh.due(self.store().as_ref(), tells, bounds, None)?)
    }

    /// The members whose conversation is over, each with by what.
    fn over(&self, reviews: Option<&FreshReviews>) -> Outcome<Vec<String>> {
        let due = self.due(reviews)?;
        Ok(due.into_values().map(|due| due.over.to_string()).collect())
    }

    /// The sessions that begin an empty conversation before anything new, each with the row it ended.
    fn awaiting(&self) -> Outcome<Vec<(String, EndedRow)>> {
        let roster = Roster::of(self.store())?;
        Ok(self
            .co("dev-row")
            .awaiting_fresh(&roster, None)?
            .into_iter()
            .collect())
    }
}

/// A row that its member began in an earlier conversation keeps this one past another row's end, until it is handed in or
/// parked. Break: look only at the rows taken in this conversation.
#[test]
fn a_row_begun_before_this_conversation_keeps_it() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let taken = "dev-row (took; was free (developer))";
    let plan = |waits: &str| desk.plan(&[("A", taken, waits, "open")]);
    plan("any")?;
    desk.write_as("dev-row", takes("A"))?;
    desk.begins("dev-row", "c-1", HEARD, true)?;
    let desk = desk.later();
    desk.logs_end("dev-row", "Z", None)?;
    assert_eq!(desk.over(None)?, [""; 0], "it writes A");
    let ended = [format!("ended row `Z` of {}", desk.task)];
    desk.stand(&["A"], &Next::Approve(Vec::new()))?;
    assert_eq!(desk.over(None)?, ended, "A is handed in");
    desk.stand(&["A"], &Next::Finish)?;
    assert_eq!(desk.over(None)?, [""; 0], "its draft is not handed in");
    Ok(())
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

/// The take of `row` by dev-row.
fn takes(row: &str) -> Taken {
    Taken {
        role: "developer".to_owned(),
        member: "local_dev-row".to_owned(),
        name: "dev-row".to_owned(),
        row: row.to_owned(),
        repos: Vec::new(),
        word: None,
        goes_on: false,
        said: TakeSaid::default(),
    }
}

/// Dev-row lets `row` go, with its work on `branch`.
fn leaves(row: &str, branch: Option<PushRef>) -> Left {
    let said = || "said".to_owned();
    Left {
        name: "dev-row".to_owned(),
        row: row.to_owned(),
        waits: Vec::new(),
        branch,
        done: said(),
        left: said(),
        tried: said(),
        known: said(),
        changes: said(),
        because: None,
        back: None,
        handed_on: BTreeMap::new().into(),
    }
}

/// Dev-row begins anew after it let row A go, and the row ends at its merge. Break: end the conversation of a member for a
/// row that it no longer had.
#[test]
fn a_rows_end_counts_for_nobody_who_let_it_go() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    desk.write_as("dev-row", takes("A"))?;
    let pushed = PushRef {
        repo: REPO.parse()?,
        branch: "gate".to_owned(),
    };
    desk.write_as("dev-row", leaves("A", Some(pushed)))?;
    desk.begins("dev-row", "c-1", HEARD, true)?;
    let desk = desk.later();
    desk.logs_end(MANAGER, "A", None)?;
    assert_eq!(desk.awaiting()?, []);
    Ok(())
}

/// Dev-row took row A, and dev-two writes its end after a look, then takes it. Breaks: end the conversation of whoever
/// writes the line, or of whoever takes the row later; or count a word on a look.
#[test]
fn a_rows_end_counts_for_whoever_took_it() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    for (key, conversation) in [("dev-row", "c-1"), ("dev-two", "c-2")] {
        desk.begins(key, conversation, HEARD, false)?;
    }
    desk.write_as("dev-row", takes("**A**"))?;
    let mut desk = desk.later();
    let seen = LookEnded {
        row: "A".to_owned(),
        found: Found::Works("the page shows both rows".to_owned()),
        shown: Vec::new(),
        unsaid: Vec::new(),
    };
    desk.write_as("dev-two", seen)?;
    assert_eq!(desk.awaiting()?, []);
    desk.logs_end("dev-two", "A", None)?;
    let awaiting = desk.awaiting()?;
    let sessions: Vec<_> = awaiting.iter().map(|(session, _)| session).collect();
    assert_eq!(sessions, ["local_dev-row"]);
    desk.go_to("2026-12-17T12:00:00+00:00".parse()?);
    let again = Taken {
        member: "local_dev-two".to_owned(),
        name: "dev-two".to_owned(),
        ..takes("A")
    };
    desk.write_as("dev-two", again)?;
    assert_eq!(desk.awaiting()?, awaiting);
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
/// the row goes on after it without what the member knew; or let a wait of a moment free it.
#[test]
fn a_member_keeps_its_memory_while_it_writes_a_row_it_took_beside() -> Outcome {
    let mut desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    desk = desk.later();
    // It takes B with it: both fit into what a member may hold.
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.logs_end("dev-row", "A", None)?;
    fs::write(
        desk.path("plan.md"),
        desk.file("plan.md").replacen("| open |", "| done |", 1),
    )?;
    let begins = |desk: &Desk| -> Outcome<Vec<String>> {
        let roster = Roster::of(desk.store())?;
        let due = desk.co("dev-row").due_fresh(&roster, None)?;
        Ok(due
            .into_values()
            .map(|due| match due.over {
                Over::Row(ended) => ended.row,
                over => over.to_string(),
            })
            .collect())
    };
    assert_eq!(begins(&desk)?, [""; 0], "it writes B");
    assert_eq!(
        desk.awaiting()?,
        [],
        "nothing begins it anew, so it waits for nothing"
    );
    desk.staff(Change::Held {
        at: LATER.parse()?,
        entry: "W-0001".to_owned(),
        words: "stop all but F".to_owned(),
        except: [format!("{}/F", desk.task)].into(),
    })?;
    assert_eq!(begins(&desk)?, [""; 0], "B goes on after the hold");
    let plan = desk.file("plan.md");
    let (before, after) = plan.rsplit_once("| any |").ok_or("B waits for nothing")?;
    fs::write(desk.path("plan.md"), format!("{before}| Q-0001 |{after}"))?;
    desk.questions.0.replace(None);
    begins(&desk).expect_err("nobody tells the questions");
    let open = Stands::Open {
        asker: "local_dev".to_owned(),
        what: "Which colour?".to_owned(),
        beside: Vec::new(),
    };
    let start: Timestamp = LATER.parse()?;
    for (minutes, stands, begun) in [
        (14, open.clone(), Vec::new()),
        (16, open, vec!["A".to_owned()]),
        (16, Stands::Ended(HEARD.parse()?), Vec::new()),
    ] {
        desk.go_to(start + Duration::from_secs(minutes * 60));
        desk.questions
            .0
            .replace(Some(vec![question("Q-0001", stands)?]));
        assert_eq!(
            begins(&desk)?,
            begun,
            "B waits for a question for {minutes} minutes, then it is answered"
        );
    }
    desk.linked_to(&desk.task, "https://github.com/acme/shop/pull/12")?;
    assert_eq!(begins(&desk)?, ["A"], "B is in review");
    Ok(())
}

/// A member ended A and asked about B, which it took with it. Break: let the take count the question and the daemon not,
/// and the member may take no row before an empty conversation that nobody begins.
#[test]
fn a_take_and_the_daemon_agree_on_a_row_that_waits_for_an_answer() -> Outcome {
    let start: Timestamp = LATER.parse()?;
    for (minutes, begins) in [(14, false), (16, true)] {
        let mut desk = desk(ForWhom::Every(Every::All))?;
        let free = "free (developer)";
        desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        desk = desk.later();
        desk.co("dev-row").take(desk.id(), "A")?;
        desk.logs_end("dev-row", "A", None)?;
        let plan = desk.file("plan.md").replacen("| open |", "| done |", 1);
        fs::write(
            desk.path("plan.md"),
            format!("{}\n| F | {free} | any | open |\n", plan.trim_end()),
        )?;
        let asked = OpenQuestion {
            task: desk.id().clone(),
            row: Some("B".to_owned()),
            at: start.into(),
        };
        let moves = Moves {
            questions: [asked].into(),
            ..Moves::default()
        };
        desk.moved_by("dev-row", moves.clone())?;
        desk.go_to(start + Duration::from_secs(minutes * 60));
        assert_eq!(desk.due(None)?.len(), usize::from(begins), "{minutes}");
        let wanted = Wanted {
            moves,
            ..Wanted::from("F")
        };
        let refused = desk.co("dev-row").take(desk.id(), wanted).refused();
        let anew = refused.starts_with("you ended row A of ");
        assert_eq!(anew, begins, "after {minutes} minutes: {refused}");
    }
    Ok(())
}

/// Who may take no row before an empty conversation is always one that begins it. Breaks: refuse a take by the ended row
/// alone; read the board without how far its rows are, and a merged row holds the conversation; or take a stopped row for
/// one with nothing to write.
#[test]
fn a_take_waits_for_an_empty_conversation_that_begins() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.logs_end("dev-row", "A", None)?;
    let plan = desk.file("plan.md").replacen("| open |", "| done |", 1);
    fs::write(
        desk.path("plan.md"),
        format!("{}\n| F | {free} | any | open |\n", plan.trim_end()),
    )?;
    for (next, begins) in [
        (Next::Look, true),
        (Next::Serve, true),
        (Next::Write, false),
        (Next::Lift(Box::new(Next::Write)), false),
    ] {
        desk.stand(&["B"], &next)?;
        assert_eq!(desk.due(None)?.len(), usize::from(begins), "{next:?}");
        assert_eq!(desk.awaiting()?.len(), usize::from(begins), "{next:?}");
        let refused = desk.co("dev-row").take(desk.id(), "F").refused();
        let anew = refused.starts_with("you ended row A of ");
        assert_eq!(anew, begins, "{next:?}: {refused}");
    }
    Ok(())
}

/// Break: read only the open tasks when refusing a take, and ending the last row of a task that closed since no longer
/// asks for an empty conversation.
#[test]
fn a_take_waits_for_an_empty_conversation_after_the_ended_task_closes() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open")])?;
    let other: TaskId = desk.staffed_beside()?.parse()?;
    fs::write(
        desk.store().root().join(other.as_str()).join("plan.md"),
        format!(
            "| task | owner | files | state |\n|---|---|---|---|\n| B | {free} | any | open |\n"
        ),
    )?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.logs_end("dev-row", "A", None)?;
    let plan = desk.file("plan.md").replacen("| open |", "| done |", 1);
    fs::write(desk.path("plan.md"), plan)?;
    desk.write_as("manager", step(Step::Done, "done"))?;
    let refused = desk.co("dev-row").take(&other, "B").refused();
    assert!(
        refused.starts_with(&format!("you ended row A of {}:", desk.task)),
        "{refused}"
    );
    Ok(())
}

/// Breaks: ask for an empty conversation after any let-go; look for the branch alone; or take what the member wrote
/// before it took the row for work on it.
#[test]
fn a_row_let_go_before_it_was_begun_ends_no_conversation() -> Outcome {
    let let_go = |branch: Option<PushRef>, named: Option<&str>| -> Outcome<usize> {
        let desk = desk(ForWhom::Every(Every::All))?;
        desk.plan(&[("A", "free (developer)", "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        let desk = desk.later();
        let request = |row: &str| PrRow {
            url: pull("https://github.com/acme/shop/pull/12").into(),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        desk.write_as("dev-row", request("A"))?;
        desk.co("dev-row").take(desk.id(), "A")?;
        if let Some(row) = named {
            desk.write_as("dev-row", request(row))?;
        }
        desk.write_as("dev-row", leaves("A", branch))?;
        Ok(desk.awaiting()?.len())
    };
    let branch = PushRef {
        repo: REPO.parse()?,
        branch: "till".to_owned(),
    };
    assert_eq!(let_go(None, None)?, 0);
    assert_eq!(let_go(None, Some("B"))?, 0);
    assert_eq!(let_go(None, Some("A"))?, 1);
    assert_eq!(let_go(Some(branch), None)?, 1);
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

/// The next piece ends the conversation of the one before once that is handed in; a mend beside a piece in work does not,
/// nor a row that joins its request, nor the first take of an empty conversation. Breaks: end it whatever stands of the
/// piece before; count a take that joins; count one before which nothing was done; or count a take beside a row in work.
#[test]
fn the_next_piece_begins_in_an_empty_conversation() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[
        ("A", free, "any", "open"),
        ("B", free, "any", "open"),
        ("C", free, "any", "open"),
        ("D", free, "any", "open"),
        ("E", free, "any", "open"),
    ])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    let takes = |row: &str, joins: Option<&str>| {
        desk.co("dev-row").take(
            desk.id(),
            Wanted {
                rows: vec![row.to_owned()],
                said: TakeSaid {
                    alone: Some("one at a time".to_owned()),
                    joins: joins.map(str::to_owned),
                    // The rows before are in work, and what broke goes ahead of them.
                    mend: joins.is_none().then(|| "the bell".to_owned()),
                    ..TakeSaid::default()
                },
                ..Wanted::from(row)
            },
        )
    };
    takes("A", None)?;
    assert_eq!(desk.over(None)?, [""; 0], "it is the first piece");
    takes("B", Some("A"))?;
    assert_eq!(desk.over(None)?, [""; 0], "B goes into A's request");
    assert!(!takes("C", None)?.anew);
    assert_eq!(desk.over(None)?, [""; 0], "A and B are in work");
    desk.stand(&["A", "B"], &Next::Approve(Vec::new()))?;
    assert_eq!(
        desk.over(None)?,
        [""; 0],
        "C began beside them and is in work"
    );
    desk.stand(&["A", "B", "C"], &Next::Approve(Vec::new()))?;
    assert!(takes("D", None)?.anew);
    let task = &desk.task;
    assert_eq!(desk.over(None)?, [format!("took row `D` of {task}")]);
    let fifth = takes("E", None).refused();
    assert!(fifth.contains("take the next row there"), "{fifth}");
    desk.begins("dev-row", "c-2", CLEARED, true)?;
    assert_eq!(desk.over(None)?, [""; 0], "the empty one holds D alone");
    Ok(())
}

/// A piece that a member takes while the one before has long waited for somebody else begins in an empty conversation;
/// beside one that waits since a moment ago, or with a test that goes on, it goes on in the same. Breaks: ask what is in
/// work without what moves it on; or without for how long.
#[test]
fn a_piece_taken_while_another_waits_begins_in_an_empty_conversation() -> Outcome {
    let anew = |waits: &dyn Fn(TaskId) -> Outcome<Moves>| -> Outcome<(bool, usize)> {
        let desk = desk(ForWhom::Every(Every::All))?;
        let free = "free (developer)";
        desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        let desk = desk.later();
        let first = Wanted {
            said: TakeSaid {
                alone: Some("one at a time".to_owned()),
                ..TakeSaid::default()
            },
            ..Wanted::from("A")
        };
        desk.co("dev-row").take(desk.id(), first)?;
        let next = Wanted {
            said: TakeSaid {
                mend: Some("the bell".to_owned()),
                ..TakeSaid::default()
            },
            moves: waits(desk.id().clone())?,
            ..Wanted::from("B")
        };
        let took = desk.co("dev-row").take(desk.id(), next)?;
        Ok((took.anew, desk.over(None)?.len()))
    };
    let question = |task: TaskId, at: &str| -> Outcome<Moves> {
        let asked = OpenQuestion {
            task,
            row: Some("A".to_owned()),
            at: at.parse()?,
        };
        Ok(Moves {
            questions: [asked].into(),
            ..Moves::default()
        })
    };
    assert_eq!(
        anew(&|task| question(task, "2026-12-17T10:40:00+00:00"))?,
        (true, 1)
    );
    assert_eq!(
        anew(&|task| question(task, "2026-12-17T10:50:00+00:00"))?,
        (false, 0)
    );
    let run = |task| {
        Ok(Moves {
            runs: [(task, Some("A".to_owned()))].into(),
            ..Moves::default()
        })
    };
    assert_eq!(anew(&run)?, (false, 0));
    Ok(())
}

/// Mending what a review asked for is work on the row, though all that the log has of it is the author's own verdict; the
/// verdict on another's request is none. Breaks: count links and ends alone; or take any verdict for work on a row.
#[test]
fn a_conversation_that_mended_a_row_ends_at_the_next_piece() -> Outcome {
    let judged = |author: &str| -> Outcome<Vec<String>> {
        let mut desk = desk(ForWhom::Every(Every::All))?;
        let taken = "dev-row (took; was free (developer))";
        desk.plan(&[("A", taken, "any", "open"), ("B", taken, "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        let start: Timestamp = LATER.parse()?;
        desk.go_to(start);
        desk.write_as("dev-row", takes("A"))?;
        let shop = "https://github.com/acme/shop/pull/12";
        desk.write_as(author, linked(shop))?;
        desk.write_as(
            author,
            PrRow {
                url: pull(shop).into(),
                row: "A".to_owned(),
                beside: Vec::new(),
            },
        )?;
        desk.go_to(start + Duration::from_secs(60));
        desk.co("dev-row")
            .sum_up(desk.id(), "A", "It is with its reviewers.")?;
        desk.begins("dev-row", "c-2", "2026-12-17T11:02:00+00:00", true)?;
        desk.go_to(start + Duration::from_secs(180));
        desk.judges("dev-row", 12, "b")?;
        desk.go_to(start + Duration::from_secs(240));
        desk.write_as("dev-row", takes("B"))?;
        let due = desk.due(None)?;
        Ok(due
            .into_values()
            .flat_map(|due| due.unsummed)
            .map(|row| row.row)
            .collect())
    };
    assert_eq!(judged("dev-row")?, ["A"]);
    assert_eq!(judged("dev-two")?, [""; 0]);
    Ok(())
}

/// A conversation that began with a piece worked on it, whatever the log has of that. Breaks: count what the log has since it
/// began alone; or count a piece that an earlier one has written of.
#[test]
fn a_conversation_that_began_with_a_piece_ends_at_the_next_one() -> Outcome {
    let desk_at_b = || -> Outcome<Desk> {
        let mut desk = desk(ForWhom::Every(Every::All))?;
        let taken = "dev-row (took; was free (developer))";
        desk.plan(&[
            ("A", taken, "any", "open"),
            ("B", taken, "any", "open"),
            ("C", taken, "any", "open"),
        ])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        desk.go_to(LATER.parse()?);
        desk.write_as("dev-row", takes("A"))?;
        desk.write_as("dev-row", takes("B"))?;
        Ok(desk)
    };
    let start: Timestamp = LATER.parse()?;
    let after = |seconds: u64| start + Duration::from_secs(seconds);
    let unsummed = |desk: &Desk| -> Outcome<Vec<String>> {
        let due = desk.due(None)?.into_values();
        Ok(due
            .flat_map(|due| due.unsummed)
            .map(|row| row.row)
            .collect())
    };
    let mut desk = desk_at_b()?;
    desk.begins("dev-row", "c-2", "2026-12-17T11:01:00+00:00", true)?;
    assert_eq!(desk.over(None)?, [""; 0], "it goes on with B");
    desk.go_to(after(120));
    desk.write_as("dev-row", takes("C"))?;
    assert_eq!(unsummed(&desk)?, ["B"]);

    let mut desk = desk_at_b()?;
    desk.go_to(after(30));
    desk.co("dev-row").sum_up(desk.id(), "B", "It is built.")?;
    desk.begins("dev-row", "c-3", "2026-12-17T11:01:00+00:00", true)?;
    desk.go_to(after(120));
    desk.write_as("dev-row", takes("C"))?;
    assert_eq!(desk.over(None)?, [""; 0], "it knows of B no more");
    Ok(())
}

/// A next piece that its member lets go again is none to begin with, and another may be taken in its place; one that the
/// owner's word puts it on is none either. Breaks: keep the piece once it was taken; or end it at any take.
#[test]
fn a_next_piece_let_go_ends_no_conversation() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    desk.write_as("dev-row", takes("A"))?;
    desk.write_as("dev-row", takes("B"))?;
    let task = &desk.task;
    assert_eq!(desk.over(None)?, [format!("took row `B` of {task}")]);
    desk.write_as("dev-row", leaves("B", None))?;
    assert_eq!(desk.over(None)?, [""; 0]);
    let by_word = Taken {
        word: Some("W-0001".parse()?),
        ..takes("B")
    };
    desk.write_as("dev-row", by_word)?;
    assert_eq!(desk.over(None)?, [""; 0], "A may be in work");
    Ok(())
}

/// The conversation is cleared once each row worked on has a summary of what was done last, and the next one reads what is
/// open. Breaks: take a summary of the last conversation; leave a row out; or ask for one of the row just taken.
#[test]
fn a_summary_of_each_row_worked_on_ends_the_conversation() -> Outcome {
    let mut desk = desk(ForWhom::Every(Every::All))?;
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let start: Timestamp = LATER.parse()?;
    let row = desk
        .file("plan.md")
        .lines()
        .last()
        .ok_or("row A")?
        .replacen('A', "F", 1);
    desk.go_to(start);
    desk.co("dev-row").take(desk.id(), "A")?;
    let plan = desk.file("plan.md");
    fs::write(
        desk.path("plan.md"),
        format!("{}\n{row}\n", plan.trim_end()),
    )?;
    desk.go_to(start + Duration::from_secs(60));
    desk.stand(&["A"], &Next::Approve(Vec::new()))?;
    let next = Wanted {
        said: TakeSaid {
            mend: Some("the bell".to_owned()),
            ..TakeSaid::default()
        },
        ..Wanted::from("F")
    };
    let took = desk.co("dev-row").take(desk.id(), next)?;
    assert!(took.anew);
    let again = desk.co("dev-row").has_taken(desk.id(), "F")?;
    assert_eq!(
        again.map(|took| took.row.id().to_owned()),
        Some("F".to_owned())
    );
    assert!(desk.co("dev-two").has_taken(desk.id(), "F")?.is_none());
    let due = |desk: &Desk| -> Outcome<Due> {
        let mut due = desk.due(None)?;
        Ok(due.remove("local_dev-row").ok_or("it took F")?)
    };
    let asked = due(&desk)?;
    assert!(!asked.clears());
    let text = asked.asks_summary();
    assert!(
        text.contains(&format!("`co summary {} A --body-file -`", desk.task))
            && !text.contains(&format!("co summary {} F", desk.task)),
        "{text}"
    );
    assert!(desk.co("dev-two").sum_up(desk.id(), "A", "mine").is_err());
    desk.go_to(start + Duration::from_secs(120));
    desk.co("dev-row")
        .sum_up(desk.id(), "A", "The lock is built.")?;
    let summed = due(&desk)?;
    assert!(summed.clears());
    let first = summed.begins();
    for told in [
        format!("Begin with row `F` of {}", desk.task),
        format!("how far it is: `co summary {} A`", desk.task),
    ] {
        assert!(first.contains(&told), "{first}");
    }
    let open = |row: &str, waits: Option<&str>| -> Outcome<String> {
        let open = OpenRow {
            row: format!("{}/{row}", desk.task).parse()?,
            waits: waits.map(str::to_owned),
            requests: Vec::new(),
            summary: Some("The lock is built.\nThe key is not.".to_owned()),
        };
        let due = Due {
            open: vec![open],
            ..summed.clone()
        };
        Ok(due.begins())
    };
    let whole =
        "you can go on with it; how far it is:\n  The lock is built.\n  The key is not.";
    assert!(open("A", None)?.ends_with(whole));
    assert!(!open("A", Some("its review"))?.contains("The lock"));
    assert!(!open("F", None)?.contains("The lock"), "its take prints it");
    let read = SummaryOf::read(&**desk.store(), desk.id(), "A")?.to_string();
    assert!(read.ends_with(":\nThe lock is built."), "{read}");
    Ok(())
}

/// Breaks: count a summary from the row's end alone, and a member that worked on after it loses what it did since.
#[test]
fn a_summary_older_than_what_the_member_wrote_since_is_asked_for_anew() -> Outcome {
    let mut desk = desk(ForWhom::Every(Every::All))?;
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let start: Timestamp = LATER.parse()?;
    desk.go_to(start);
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.go_to(start + Duration::from_secs(60));
    desk.co("dev-row").sum_up(desk.id(), "A", "Half of it.")?;
    desk.go_to(start + Duration::from_secs(120));
    desk.logs_end("dev-row", "A", None)?;
    fs::write(
        desk.path("plan.md"),
        desk.file("plan.md").replacen("| open |", "| done |", 1),
    )?;
    let clears = |desk: &Desk| -> Outcome<Vec<bool>> {
        Ok(desk.due(None)?.values().map(Due::clears).collect())
    };
    assert_eq!(clears(&desk)?, [false], "it ended A since");
    desk.go_to(start + Duration::from_secs(180));
    desk.co("dev-row").sum_up(desk.id(), "A", "All of it.")?;
    assert_eq!(clears(&desk)?, [true]);
    Ok(())
}

/// Breaks: ask for the summary of a row that ended with its merge; or for none of one that ended without.
#[test]
fn a_row_that_ended_with_its_merge_needs_no_summary() -> Outcome {
    let url = "https://github.com/acme/shop/pull/12";
    for (state, clears) in [(PrState::Merged, true), (PrState::Closed, false)] {
        let mut desk = desk(ForWhom::Every(Every::All))?;
        desk.plan(&[("A", "free (developer)", "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        desk = desk.later();
        desk.co("dev-row").take(desk.id(), "A")?;
        desk.linked_to(&desk.task, url)?;
        let row = PrRow {
            url: pull(url).into(),
            row: "A".to_owned(),
            beside: Vec::new(),
        };
        desk.write_as("dev-row", row)?;
        let settled = PrSettled {
            url: pull(url).into(),
            state,
        };
        desk.write_as("dev-row", settled)?;
        desk.logs_end("dev-row", "A", None)?;
        fs::write(
            desk.path("plan.md"),
            desk.file("plan.md").replacen("| open |", "| done |", 1),
        )?;
        let due: Vec<bool> = desk.due(None)?.values().map(Due::clears).collect();
        assert_eq!(due, [clears], "{state:?}");
    }
    Ok(())
}

/// The rule that `after` reviews of `members` end a conversation, `latest` of them in any case.
fn rule(members: ForWhom, after: u8, latest: u8) -> FreshReviews {
    let number = |number| NonZeroU8::new(number).expect("a number");
    FreshReviews {
        members,
        after: number(after),
        latest: number(latest),
        rest: None,
        leads: None,
    }
}

/// Breaks: take a missing file for a rule; read 0 as a number; let the latest come first; or pass over an unknown key.
#[test]
fn the_settings_say_whose_reviews_end_a_conversation_and_how_many() -> Outcome {
    let build = tempfile::tempdir()?;
    let read = || FreshReviews::of(&Build::at(build.path().to_owned()));
    assert_eq!(read()?, None);
    let good = "for = [\"ada-1\"]\nafter = 7\nlatest = 10\n";
    fs::write(build.path().join("fresh.toml"), good)?;
    assert_eq!(
        read()?,
        Some(rule(ForWhom::Members(vec!["ada-1".to_owned()]), 7, 10))
    );
    for (part, bad) in [
        ("after = 7", "after = 0"),
        ("after = 7", "after = 11"),
        ("latest", "last"),
    ] {
        fs::write(build.path().join("fresh.toml"), good.replace(part, bad))?;
        read().expect_err(bad);
    }
    let rest = "[rest]\nover = 100000\ncached = \"1h\"\n";
    fs::write(build.path().join("fresh.toml"), format!("{good}{rest}"))?;
    assert_eq!(read()?.and_then(|rule| rule.rest), Some(REST));
    for (part, bad) in [("1h", "soon"), ("cached", "kept"), ("over = 100000\n", "")] {
        let written = format!("{good}{}", rest.replace(part, bad));
        fs::write(build.path().join("fresh.toml"), written)?;
        read().expect_err(bad);
    }
    // Asked for an hour before, a summary would follow each turn.
    for (before, is_read) in [("10m", true), ("1h", false)] {
        let written = format!("{good}{rest}summed_before = \"{before}\"\n");
        fs::write(build.path().join("fresh.toml"), written)?;
        assert_eq!(read().is_ok(), is_read, "{before}");
    }
    let leads = "[leads]\nover = 200000\n";
    fs::write(build.path().join("fresh.toml"), format!("{good}{leads}"))?;
    let read_leads = read()?.and_then(|rule| rule.leads);
    assert_eq!(read_leads, Some(FreshLeads { over: 200_000 }));
    Ok(())
}

/// When a long conversation at rest is over.
const REST: FreshRest = FreshRest {
    over: 100_000,
    cached: Duration::from_secs(3600),
    summed_before: None,
};

/// Breaks: end a short conversation, a team lead's or one whose member writes a row it took; clear one that the cache still
/// holds; keep one whose account reached its limit; or end one whose member waits for an answer since a moment ago.
#[test]
fn a_long_conversation_at_rest_ends_once_its_cache_does() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    desk.hire(TEAM_LEAD, TEAM_LEAD, "claude")?;
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    for key in ["dev-row", TEAM_LEAD] {
        desk.begins(key, "c-1", HEARD, false)?;
    }
    let desk = desk.later();
    let now = desk.store().now();
    let ago = |minutes: i64, tokens: u64, limited: bool| LastCall {
        tokens,
        at: now - SignedDuration::from_mins(minutes),
        limited,
    };
    let due = |key: &str, last: LastCall| -> Outcome<Option<Due>> {
        let Some(cold) = REST.cold(last, now) else {
            return Ok(None);
        };
        let (roster, session) = (Roster::of(desk.store())?, format!("local_{key}"));
        let co = desk.co("dev-row");
        Ok(co.due_at_rest(&roster, &session, cold)?)
    };
    let clears = |last: LastCall| -> Outcome<Option<bool>> {
        Ok(due("dev-row", last)?.map(|due| due.clears()))
    };
    let cold = ago(60, 100_001, false);
    assert_eq!(REST.cache(cold), Cache::Until(now.into()));
    assert_eq!(REST.cache(ago(1, 1, true)), Cache::Limited);
    assert_eq!(
        due("dev-row", ago(60, 100_000, false))?,
        None,
        "it is short"
    );
    assert_eq!(due(TEAM_LEAD, cold)?, None, "a lead keeps its own");
    assert_eq!(clears(cold)?, Some(true));
    assert_eq!(
        clears(ago(59, 100_001, false))?,
        Some(false),
        "the cache holds it"
    );
    assert_eq!(
        clears(ago(1, 100_001, true))?,
        Some(true),
        "another account serves"
    );
    desk.co("dev-row").take(desk.id(), "A")?;
    assert_eq!(due("dev-row", cold)?, None, "it writes row A");
    desk.begins("dev-row", "c-2", CLEARED, true)?;
    assert_eq!(due("dev-row", cold)?, None, "it took A before this one");
    let asked = OpenQuestion {
        task: desk.id().clone(),
        row: Some("A".to_owned()),
        at: "2026-12-17T10:50:00+00:00".parse()?,
    };
    let moves = Moves {
        questions: [asked].into(),
        ..Moves::default()
    };
    desk.moved_by("dev-row", moves)?;
    let limited = ago(1, 100_001, true);
    assert_eq!(due("dev-row", limited)?, None, "it stays with A");
    desk.asks_for("dev-row", Some("A"))?;
    assert!(due("dev-row", limited)?.is_some(), "A has waited long");
    Ok(())
}

/// Breaks: end a team lead's conversation at the bound itself, in the middle of a review, or only once a summary stands; end a
/// developer's by the same rule; or send the lead to a note that it never wrote.
#[test]
fn a_team_leads_long_conversation_ends_without_a_note() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    desk.hire(TEAM_LEAD, TEAM_LEAD, "claude")?;
    let (roster, now) = (Roster::of(desk.store())?, desk.store().now());
    let due = |key: &str, tokens: u64| -> Outcome<Option<Due>> {
        let member = roster.by_session(&format!("local_{key}")).ok_or(key)?;
        let last = LastCall {
            tokens,
            at: now,
            limited: false,
        };
        let rule = FreshLeads { over: 200_000 };
        Ok(Due::of_lead(rule, member, HEARD.parse()?, last))
    };
    assert_eq!(due(TEAM_LEAD, 200_000)?, None);
    assert_eq!(due("dev-row", 200_001)?, None);
    let over = due(TEAM_LEAD, 200_001)?.ok_or("it is long")?;
    assert!(over.clears(), "the cache and a summary play no part");
    let reviews = |reviews| LeftOpen {
        reviews,
        ..LeftOpen::default()
    };
    assert_eq!(over.clone().leaving(reviews(true)), None);
    let begins = over.leaving(reviews(false)).ok_or("no review")?.begins();
    assert!(
        begins.contains("co staff overview") && !begins.contains("next.md"),
        "{begins}"
    );
    Ok(())
}

/// Breaks: end it by reviews where the settings give no number, or for a member they do not name; count a request twice, or the member's own; end it a review
/// early; or keep the member from a row while its count is reached.
#[test]
fn enough_reviews_of_others_requests_end_a_conversation() -> Outcome {
    for (named, over) in [
        (None, vec![]),
        (Some("dev-two"), vec![]),
        (Some("dev-row"), vec!["reviewed 2 requests".to_owned()]),
    ] {
        let desk = desk(ForWhom::Every(Every::All))?;
        let reviews =
            named.map(|name| rule(ForWhom::Members(vec![name.to_owned()]), 2, 3));
        let reviews = reviews.as_ref();
        desk.begins("dev-row", "c-1", HEARD, false)?;
        let desk = desk.later();
        desk.linked_to(&desk.task, "https://github.com/acme/shop/pull/12")?;
        for (request, letter) in [(12, "a"), (21, "a"), (21, "b")] {
            desk.judges("dev-row", request, letter)?;
        }
        assert_eq!(
            desk.over(reviews)?,
            [""; 0],
            "{named:?}: one of another, twice"
        );
        desk.judges("dev-row", 22, "a")?;
        assert_eq!(desk.over(reviews)?, over, "{named:?}");
        assert_eq!(desk.awaiting()?, [], "{named:?}: it may take a row");
    }
    Ok(())
}

/// Breaks: end it while another round of a request it judged is open; hold on to it for one that merged; or hold on for good
/// where rounds never end.
#[test]
fn another_round_keeps_the_memory_up_to_the_latest_number() -> Outcome {
    let mut desk = desk(ForWhom::Every(Every::All))?;
    let reviews = rule(ForWhom::Every(Every::All), 2, 4);
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let start: Timestamp = LATER.parse()?;
    let mut minutes = 0;
    let mut judges = |desk: &mut Desk, key: &str, request: u32, letter: &str| {
        minutes += 1;
        desk.go_to(start + Duration::from_secs(60 * minutes));
        desk.judges(key, request, letter)
    };
    judges(&mut desk, "dev-row", 21, "a")?;
    judges(&mut desk, "dev-two", 21, "b")?;
    judges(&mut desk, "dev-row", 22, "a")?;
    assert_eq!(
        desk.over(Some(&reviews))?,
        [""; 0],
        "21 is at a newer commit"
    );
    judges(&mut desk, "dev-row", 23, "a")?;
    assert_eq!(desk.over(Some(&reviews))?, [""; 0]);
    judges(&mut desk, "dev-row", 24, "a")?;
    assert_eq!(
        desk.over(Some(&reviews))?,
        ["reviewed 4 requests"],
        "the latest number"
    );
    Ok(())
}

/// Break: look only at rows taken in the same conversation, and a member that a compaction began anew loses what it knows of
/// the row it writes.
#[test]
fn reviews_end_no_conversation_in_the_middle_of_a_row() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let reviews = rule(ForWhom::Every(Every::All), 1, 2);
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    desk.co("dev-row").take(desk.id(), "A")?;
    let now: Timestamp = desk.store().now();
    desk.begins(
        "dev-row",
        "c-1",
        &At::from(now + Duration::from_secs(60)).to_string(),
        true,
    )?;
    let mut desk = desk;
    desk.go_to(now + Duration::from_secs(120));
    desk.judges("dev-row", 21, "a")?;
    assert_eq!(desk.over(Some(&reviews))?, [""; 0], "it writes A");
    fs::write(
        desk.path("plan.md"),
        desk.file("plan.md").replacen("| open |", "| done |", 1),
    )?;
    assert_eq!(desk.over(Some(&reviews))?, ["reviewed a request"]);
    Ok(())
}

/// Breaks: end it while a call that the member read waits for its verdict; let that hold a row's end or the latest number too;
/// or leave the member's asks and holds out of the text that opens the next one.
#[test]
fn a_review_under_way_keeps_the_memory_and_the_next_conversation_hears_what_is_open()
-> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let reviews = rule(ForWhom::Every(Every::All), 1, 2);
    desk.begins("dev-row", "c-1", HEARD, false)?;
    desk.begins("dev-two", "c-2", HEARD, false)?;
    let desk = desk.later();
    let due = |key: &str| -> Outcome<Due> {
        let mut due = desk.due(Some(&reviews))?;
        Ok(due.remove(&format!("local_{key}")).ok_or("it is over")?)
    };
    let reading = LeftOpen {
        asks: vec!["M-200007".parse()?],
        owed: vec![Owed {
            id: "M-200009".parse()?,
            from: "aide-1".to_owned(),
            text: "Which bolts?".to_owned(),
        }],
        holds: vec![(
            "https://github.com/acme/shop/pull/30".parse()?,
            "see M-200007".to_owned(),
        )],
        reviews: true,
    };
    desk.judges("dev-row", 21, "a")?;
    desk.logs_end("dev-two", "A", None)?;
    assert_eq!(due("dev-row")?.leaving(reading.clone()), None);
    assert!(due("dev-row")?.is_summed(), "its verdict is on the request");
    let row = due("dev-two")?
        .leaving(reading.clone())
        .ok_or("a row's end")?
        .begins();
    assert!(
        row.contains("answered yet: M-200007.") && row.contains("see M-200007"),
        "{row}"
    );
    let read = LeftOpen {
        reviews: false,
        ..reading.clone()
    };
    let bare = due("dev-row")?.leaving(read).ok_or("no review")?;
    assert!(bare.open.is_empty(), "it has no row");
    let begins = bare.begins();
    assert!(
        begins.ends_with("\nM-200009 from aide-1:\n> Which bolts?"),
        "{begins}"
    );
    desk.judges("dev-row", 22, "a")?;
    assert!(
        due("dev-row")?.leaving(reading).is_some(),
        "the latest number"
    );
    Ok(())
}
