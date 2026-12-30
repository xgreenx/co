//! When a member goes on in the conversation that it has, and when it begins an empty one.

use std::{
    collections::BTreeMap,
    fs,
    num::NonZeroU8,
    time::Duration,
};

use co_core::{
    At,
    Body,
    Build,
    Decision,
    Every,
    Finished,
    ForWhom,
    Left,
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
    VerdictAct,
};
use co_fixtures::tasks::{
    commit_id,
    linked,
    pull,
    subject,
    verdict_of,
};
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
    free::FreeRow,
    fresh::{
        Begins,
        Due,
        FreshStart,
        OpenRow,
        Tells,
    },
    next_piece::PieceAsk::Ended,
    pr_row::RowOfPr,
    summary::SummaryOf,
    wanted::Wanted,
};
use co_store::{
    Next,
    action::Action,
    exchanges::Exchanges,
    fresh_reviews::{
        Cache,
        FreshLeads,
        FreshRest,
        FreshReviews,
        LastCall,
    },
    order::Subtask,
    raised::Stands,
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
    task::Tasks as _,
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
/// The rule that exchanges the chats of `members`.
fn exchanged(members: ForWhom) -> Exchanges {
    Exchanges {
        members,
        begins: "begins.jsonl".into(),
    }
}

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
            exchanges: None,
        };
        self.due_by(&fresh)
    }

    /// The same as `fresh` says.
    fn due_by(&self, fresh: &FreshStart<'_>) -> Outcome<BTreeMap<String, Due>> {
        let tells = Tells {
            questions: &self.questions,
            stages: &&self.stages,
            moves: &&self.moves,
        };
        let bounds = Bounds { allowance: 8 };
        Ok(fresh.due(self.store().as_ref(), tells, bounds, None)?)
    }

    /// The members whose conversation is over, each with by what.
    fn over(&self, reviews: Option<&FreshReviews>) -> Outcome<Vec<String>> {
        let due = self.due(reviews)?;
        Ok(due.into_values().map(|due| due.over.to_string()).collect())
    }

    /// The conversation that `key` runs is given the work on `rows`, as their take writes it down.
    fn gives(&self, key: &str, rows: &[&str]) -> Outcome {
        let work = |row: &&str| {
            let row = Subtask {
                task: self.id().clone(),
                row: (*row).to_owned(),
            };
            Action::work("developer", row)
        };
        self.gives_actions(key, rows.iter().map(work).collect())
    }

    /// The same of `actions`.
    fn gives_actions(&self, key: &str, actions: Vec<Action>) -> Outcome {
        let roster = Roster::of(self.store())?;
        let running = roster
            .running
            .get(&format!("local_{key}"))
            .ok_or("it runs no conversation")?;
        self.co(key).given_to(&running.conversation, actions)?;
        Ok(())
    }

    /// The first open row of the plan ends.
    fn ends_first(&self) -> Outcome {
        let plan = self.file("plan.md");
        fs::write(
            self.path("plan.md"),
            plan.replacen("| open |", "| done |", 1),
        )?;
        Ok(())
    }

    /// Dev-row takes `row` alone, as what goes ahead of all that it has in work, and its conversation is given it where it
    /// goes on: whether it begins in an empty one.
    fn begins_anew(&self, row: &str) -> Outcome<bool> {
        let took = self.co("dev-row").take(self.id(), ahead(row))?;
        if !took.anew {
            self.gives("dev-row", &[row])?;
        }
        Ok(took.anew)
    }
}

/// A row that its member began in an earlier conversation keeps this one past the end of all that it was given, until it is
/// handed in. Break: look only at what this conversation was given.
#[test]
fn a_row_begun_before_this_conversation_keeps_it() -> Outcome {
    let taken = "dev-row (took; was free (developer))";
    for (next, anew) in [
        (Next::Write, false),
        (Next::Finish, false),
        (Next::Approve(Vec::new()), true),
    ] {
        let desk = desk(ForWhom::Every(Every::All))?;
        desk.plan(&[
            ("Z", taken, "any", "done"),
            ("A", taken, "any", "open"),
            ("B", "free (developer)", "any", "open"),
        ])?;
        desk.write_as("dev-row", takes("A"))?;
        desk.begins("dev-row", "c-1", HEARD, true)?;
        let desk = desk.later();
        desk.gives("dev-row", &["Z"])?;
        desk.stand(&["A"], &next)?;
        assert_eq!(desk.begins_anew("B")?, anew, "{next:?}");
    }
    Ok(())
}

/// `row` alone, ahead of whatever its member has in work.
fn ahead(row: &str) -> Wanted {
    Wanted {
        said: TakeSaid {
            alone: Some("one at a time".to_owned()),
            mend: Some("the bell".to_owned()),
            ..TakeSaid::default()
        },
        ..Wanted::from(row)
    }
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
        leaves: None,
        said: TakeSaid::default(),
    }
}

/// Dev-row takes `row` in `conversation`, which it leaves for that.
fn moves_on(row: &str, conversation: &str) -> Taken {
    Taken {
        leaves: Some(conversation.to_owned()),
        ..takes(row)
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

/// Breaks: leave out the settings' word, the manager's or the team lead's role, or what `co` knows of the session, and one
/// that nothing begins anew is told to end its conversation.
#[test]
fn nobody_begins_anew_whom_the_company_does_not_name() -> Outcome {
    let named = |name: &str| ForWhom::Members(vec![name.to_owned()]);
    for (served, role, known, anew) in [
        (named("dev-row"), "developer", true, true),
        (named("dev-two"), "developer", true, false),
        (named("dev-row"), MANAGER, true, false),
        (named("dev-row"), TEAM_LEAD, true, false),
        (named("dev-row"), "developer", false, false),
    ] {
        let desk = desk(served)?;
        desk.hire("dev-row", role, "claude")?;
        let free = format!("free ({role})");
        desk.plan(&[("A", &free, "any", "done"), ("B", &free, "any", "open")])?;
        if known {
            desk.begins("dev-row", "c-1", HEARD, false)?;
            desk.gives("dev-row", &["A"])?;
        }
        let desk = desk.later();
        desk.write_as("dev-row", moves_on("B", "c-1"))?;
        let over = desk.over(None)?.len();
        assert_eq!(over, usize::from(anew), "{role}, known: {known}");
    }
    Ok(())
}

/// Breaks: begin anew in the middle of a row that the member writes; read the plan without the questions, and a row whose
/// question is answered passes for one that waits; or with the owner's hold, and the row goes on after it without what the
/// member knew.
#[test]
fn enough_reviews_end_no_conversation_in_the_middle_of_a_row() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let reviews = rule(ForWhom::Every(Every::All), 1, 2);
    let over = |desk: &Desk| desk.over(Some(&reviews));
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    desk.co("dev-row").take(desk.id(), "A")?;
    desk.judges("dev-row", 21, "a")?;
    assert_eq!(over(&desk)?, [""; 0], "it writes A");
    desk.staff(Change::Held {
        at: LATER.parse()?,
        entry: "W-0001".to_owned(),
        words: "stop all but F".to_owned(),
        except: [format!("{}/F", desk.task)].into(),
    })?;
    assert_eq!(over(&desk)?, [""; 0], "A goes on after the hold");
    let plan = desk.file("plan.md").replacen("| any |", "| Q-0001 |", 1);
    fs::write(desk.path("plan.md"), plan)?;
    desk.questions.0.replace(None);
    over(&desk).expect_err("nobody tells the questions");
    let open = Stands::Open {
        asker: "local_dev".to_owned(),
        what: "Which colour?".to_owned(),
        beside: Vec::new(),
    };
    let reviewed = ["reviewed a request"];
    for (stands, expected) in [
        (open, &reviewed[..]),
        (Stands::Ended(HEARD.parse()?), &[][..]),
    ] {
        desk.questions
            .0
            .replace(Some(vec![question("Q-0001", stands)?]));
        assert_eq!(over(&desk)?, expected, "A waits, then it is answered");
    }
    desk.linked_to(&desk.task, "https://github.com/acme/shop/pull/12")?;
    assert_eq!(over(&desk)?, reviewed, "A is in review");
    Ok(())
}

/// A row's end leaves its member the conversation, and the next piece is named to it and taken in that; only the take ends
/// it. Breaks: end it with the row; or name nothing before an empty one.
#[test]
fn a_rows_end_ends_no_conversation() -> Outcome {
    let all = || ForWhom::Every(Every::All);
    let desk = desk(all())?.naming(all());
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("F", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    assert!(!desk.begins_anew("A")?, "it was given nothing before");
    desk.logs_end("dev-row", "A", None)?;
    desk.ends_first()?;
    assert_eq!(desk.over(None)?, [""; 0]);
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("F"));
    assert!(desk.begins_anew("F")?);
    assert_eq!(desk.over(None)?, [format!("took row `F` of {}", desk.task)]);
    Ok(())
}

/// The next piece ends the conversation, also while the one before is in review; one that joins its request does not. Breaks:
/// keep it while a row is in review; count a take that joins; or let another be taken before the empty one begins.
#[test]
fn the_next_piece_begins_in_an_empty_conversation() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    let rows = ["A", "B", "C", "D"].map(|row| (row, free, "any", "open"));
    desk.plan(&rows)?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    assert!(!desk.begins_anew("A")?, "it is the first piece");
    let joins = Wanted {
        said: TakeSaid {
            alone: Some("it is one change".to_owned()),
            joins: Some("A".to_owned()),
            ..TakeSaid::default()
        },
        ..Wanted::from("B")
    };
    assert!(!desk.co("dev-row").take(desk.id(), joins)?.anew);
    assert_eq!(desk.over(None)?, [""; 0], "B goes into A's request");
    desk.gives("dev-row", &["B"])?;
    desk.stand(&["A", "B"], &Next::Approve(Vec::new()))?;
    assert!(desk.begins_anew("C")?);
    let task = &desk.task;
    assert_eq!(desk.over(None)?, [format!("took row `C` of {task}")]);
    let fourth = desk.co("dev-row").take(desk.id(), ahead("D")).refused();
    assert!(fourth.contains("take the next row there"), "{fourth}");
    desk.begins("dev-row", "c-2", CLEARED, true)?;
    assert_eq!(desk.over(None)?, [""; 0], "the empty one holds C alone");
    Ok(())
}

/// A member with a row in review takes the next one: its conversation is left, stored or not. One that knows reviews alone, or
/// whose member still writes a row, is left only where it is stored. Breaks: let either go by the rule of the other; or go by
/// the first for a member whose conversations nobody stores.
#[test]
fn a_stored_conversation_is_left_at_any_row_that_it_does_not_know() -> Outcome {
    let named = |name: &str| ForWhom::Members(vec![name.to_owned()]);
    let review = "developer/review/acme/shop#21";
    for (knows, writes, stored, other) in [
        ("A", false, Begins::Anew, Begins::Anew),
        ("A", true, Begins::Anew, Begins::Beside),
        (review, false, Begins::Anew, Begins::Beside),
        ("B", false, Begins::Beside, Begins::Beside),
    ] {
        let desk = desk(ForWhom::Every(Every::All))?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        match knows == review {
            true => desk.gives_actions("dev-row", vec![review.parse()?])?,
            false => desk.gives("dev-row", &[knows])?,
        }
        let roster = Roster::of(desk.store())?;
        let member = roster.by_session("local_dev-row").ok_or("no member")?;
        let next = format!("{}/B", desk.task).parse()?;
        let worked = BTreeMap::new();
        for (whose, expected) in [
            (Some(named("dev-row")), stored),
            (Some(named("dev-two")), other),
            (None, other),
        ] {
            let exchanges = whose.map(exchanged);
            let fresh = FreshStart {
                served: &ForWhom::Every(Every::All),
                roster: &roster,
                reviews: None,
                exchanges: exchanges.as_ref(),
            };
            let found = fresh.begins((member, &worked), &next, writes);
            assert_eq!(
                found, expected,
                "knows {knows}, writes: {writes}, {exchanges:?}"
            );
        }
    }
    Ok(())
}

/// Dev-two goes on in an empty conversation and takes the row of dev-row, whose chat left the conversation that knows it. Breaks:
/// ask what the taker's own conversation knows, and the stored one never comes back; take one that a chat runs still for a
/// stored one; or bring one to a chat that nobody exchanges.
#[test]
fn a_first_take_is_for_the_stored_conversation_that_knows_its_row() -> Outcome {
    let every = || ForWhom::Every(Every::All);
    let other = || ForWhom::Members(vec!["dev-row".to_owned()]);
    for (left, whose, begins) in [
        (true, Some(every()), Begins::Anew),
        (false, Some(every()), Begins::First),
        (true, None, Begins::First),
        (true, Some(other()), Begins::First),
    ] {
        let desk = desk(every())?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        desk.gives("dev-row", &["A"])?;
        if left {
            desk.begins("dev-row", "c-2", HEARD, true)?;
        }
        desk.begins("dev-two", "c-3", HEARD, true)?;
        let roster = Roster::of(desk.store())?;
        let member = roster.by_session("local_dev-two").ok_or("no member")?;
        let exchanges = whose.map(exchanged);
        let fresh = FreshStart {
            served: &every(),
            roster: &roster,
            reviews: None,
            exchanges: exchanges.as_ref(),
        };
        let row = format!("{}/A", desk.task).parse()?;
        let found = fresh.begins((member, &BTreeMap::new()), &row, false);
        assert_eq!(found, begins, "left: {left}, {exchanges:?}");
    }
    Ok(())
}

/// Dev-row goes on in an empty conversation and takes a row that the one before knows. Breaks: read the settings nowhere on the
/// way to the take; or have the take not say what it leaves, and nobody exchanges the chat.
#[test]
fn a_take_by_the_settings_waits_for_the_stored_conversation() -> Outcome {
    for (members, comes_back) in [("\"all\"", true), ("[]", false)] {
        let build = tempfile::tempdir()?;
        let set = format!("for = {members}\nbegins = \"exchange-begins.jsonl\"\n");
        let desk = desk(ForWhom::Every(Every::All))?;
        let desk = desk.with_settings(build.path(), "exchange.toml", &set)?;
        desk.plan(&[("A", "free (developer)", "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        desk.gives("dev-row", &["A"])?;
        desk.begins("dev-row", "c-2", HEARD, true)?;
        let desk = desk.later();
        assert_eq!(desk.begins_anew("A")?, comes_back, "{members}");
        let took = [format!("took row `A` of {}", desk.task)];
        let took = if comes_back { &took[..] } else { &[] };
        assert_eq!(desk.over(None)?, took, "{members}");
    }
    Ok(())
}

/// A row that comes back to its member is taken in the conversation that knows it, whatever ended there since. Break: count
/// any take after a row's end as the next piece.
#[test]
fn a_row_taken_again_goes_on_in_the_conversation_that_knows_it() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "done")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    desk.gives("dev-row", &["A", "B"])?;
    assert!(!desk.begins_anew("A")?);
    assert_eq!(desk.over(None)?, [""; 0]);
    Ok(())
}

/// A reviewer takes a row while the request that it judged is open, and the second look finds its conversation. Break: let a
/// review pass for a row that the next one begins anew after.
#[test]
fn a_second_look_finds_the_conversation_past_a_row() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    let review: Action = "developer/review/acme/shop#21".parse()?;
    desk.gives_actions("dev-row", vec![review.clone()])?;
    desk.judges("dev-row", 21, "a")?;
    assert!(!desk.begins_anew("A")?, "its author may push again");
    assert_eq!(desk.over(None)?, [""; 0]);
    let roster = Roster::of(desk.store())?;
    assert!(roster.known_to("local_dev-row", "c-1").contains(&review));
    Ok(())
}

/// Who waits for somebody else takes the next row at once, in an empty conversation; a run of its own keeps it from another
/// row. Breaks: have it wait first; or free it for its own run.
#[test]
fn who_waits_for_an_answer_takes_the_next_row_at_once() -> Outcome {
    let next = |waits: &dyn Fn(TaskId) -> Outcome<Moves>| -> Outcome<Option<bool>> {
        let desk = desk(ForWhom::Every(Every::All))?;
        let free = "free (developer)";
        desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        let desk = desk.later();
        desk.begins_anew("A")?;
        let next = Wanted {
            moves: waits(desk.id().clone())?,
            ..Wanted::from("B")
        };
        let took = desk.co("dev-row").take(desk.id(), next);
        Ok(took.ok().map(|took| took.anew))
    };
    let row = || Some("A".to_owned());
    let question = |task| {
        let asked = OpenQuestion {
            task,
            row: row(),
            at: LATER.parse()?,
        };
        Ok(Moves {
            questions: [asked].into(),
            ..Moves::default()
        })
    };
    let run = |task| {
        Ok(Moves {
            runs: [(task, row())].into(),
            ..Moves::default()
        })
    };
    assert_eq!(next(&question)?, Some(true));
    assert_eq!(next(&run)?, None);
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
        desk.write_as("dev-row", moves_on("B", "c-2"))?;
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
    desk.write_as("dev-row", moves_on("C", "c-2"))?;
    assert_eq!(unsummed(&desk)?, ["B"]);

    let mut desk = desk_at_b()?;
    desk.go_to(after(30));
    desk.co("dev-row").sum_up(desk.id(), "B", "It is built.")?;
    desk.begins("dev-row", "c-3", "2026-12-17T11:01:00+00:00", true)?;
    desk.go_to(after(120));
    desk.write_as("dev-row", moves_on("C", "c-3"))?;
    assert_eq!(desk.over(None)?.len(), 1);
    assert_eq!(unsummed(&desk)?, [""; 0], "it did nothing for B");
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
    desk.write_as("dev-row", moves_on("B", "c-1"))?;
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
    desk.gives("dev-row", &["A"])?;
    desk.go_to(start + Duration::from_secs(60));
    desk.ends_first()?;
    assert!(desk.begins_anew("F")?);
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
    let told = format!("Begin with row `F` of {}", desk.task);
    assert!(first.contains(&told), "{first}");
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
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("F", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let start: Timestamp = LATER.parse()?;
    desk.go_to(start);
    desk.begins_anew("A")?;
    desk.go_to(start + Duration::from_secs(60));
    desk.co("dev-row").sum_up(desk.id(), "A", "Half of it.")?;
    desk.go_to(start + Duration::from_secs(120));
    desk.logs_end("dev-row", "A", None)?;
    desk.ends_first()?;
    desk.begins_anew("F")?;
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
        let free = "free (developer)";
        desk.plan(&[("A", free, "any", "open"), ("F", free, "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        desk = desk.later();
        desk.begins_anew("A")?;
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
        desk.ends_first()?;
        desk.begins_anew("F")?;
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
/// holds; keep one whose account reached its limit; or one whose member waits for an answer.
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
    desk.asks_for("dev-row", Some("A"))?;
    let limited = ago(1, 100_001, true);
    assert!(due("dev-row", limited)?.is_some(), "A waits for an answer");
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

/// Breaks: end it by reviews where the settings give no number, or for a member they do not name, or whose chat is
/// exchanged; count a request twice, or the member's own; end it a review
/// early.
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
        let (co, roster) = (desk.co("dev-row"), Roster::of(desk.store())?);
        let exchanges = exchanged(ForWhom::Every(Every::All));
        let fresh = FreshStart {
            served: &co.config.routing.fresh_start,
            roster: &roster,
            reviews,
            exchanges: Some(&exchanges),
        };
        let due = desk.due_by(&fresh)?;
        assert!(due.is_empty(), "an exchanged chat keeps them: {due:?}");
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

/// Breaks: end it while a call that the member read waits for its verdict; let that hold the next piece or the latest number too;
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
    let next = Taken {
        member: "local_dev-two".to_owned(),
        name: "dev-two".to_owned(),
        ..moves_on("A", "c-2")
    };
    desk.write_as("dev-two", next)?;
    assert_eq!(due("dev-row")?.leaving(reading.clone()), None);
    assert!(due("dev-row")?.is_summed(), "its verdict is on the request");
    let row = due("dev-two")?
        .leaving(reading.clone())
        .ok_or("the next piece")?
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

/// Break: take the second take of the next row in the old conversation for one in the empty one.
#[test]
fn a_next_row_taken_twice_still_begins_anew() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("F", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    assert!(!desk.begins_anew("A")?);
    desk.logs_end("dev-row", "A", None)?;
    desk.ends_first()?;
    assert!(desk.begins_anew("F")?);
    assert_eq!(desk.over(None)?.len(), 1);
    let again = || -> Outcome<bool> {
        let took = desk.co("dev-row").has_taken(desk.id(), "F")?;
        Ok(took.ok_or("it is taken")?.anew)
    };
    assert!(again()?, "in the old conversation");
    desk.begins("dev-row", "c-2", LATER, true)?;
    assert!(!again()?, "in the empty one");
    desk.begins("dev-row", "c-1", "2026-12-17T12:30:00+00:00", false)?;
    assert!(!again()?, "in the old one, once it goes on");
    Ok(())
}

/// Break: go by the name of the conversation alone, which an exchange keeps, and the chat never reads what its row is.
#[test]
fn a_row_taken_again_under_the_name_of_the_old_conversation_is_read() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("F", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    desk.write_as("dev-row", takes("A"))?;
    desk.write_as("dev-row", moves_on("F", "c-1"))?;
    desk.plan(&[("F", "dev-row (took; was free (developer))", "any", "open")])?;
    let again = || -> Outcome<bool> {
        let took = desk.co("dev-row").has_taken(desk.id(), "F")?;
        Ok(took.ok_or("it is taken")?.anew)
    };
    assert!(again()?, "in the old one");
    desk.begins("dev-row", "c-1", LATER, true)?;
    assert!(!again()?, "in the one that was laid under its name");
    Ok(())
}

/// Break: go by the first row of the next piece alone, and the others begin over the memory of the old conversation.
#[test]
fn each_row_of_the_next_piece_begins_anew() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let taken = "dev-row (took; was free (developer))";
    desk.plan(&[
        ("A", taken, "any", "open"),
        ("F", taken, "any", "open"),
        ("G", taken, "any", "open"),
    ])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    desk.write_as("dev-row", takes("A"))?;
    desk.write_as("dev-row", moves_on("F", "c-1"))?;
    let said = TakeSaid {
        joins: Some("F".to_owned()),
        ..TakeSaid::default()
    };
    desk.write_as("dev-row", Taken { said, ..takes("G") })?;
    for (row, anew) in [("F", true), ("G", true), ("A", false)] {
        let took = desk.co("dev-row").has_taken(desk.id(), row)?;
        assert_eq!(took.ok_or("it is taken")?.anew, anew, "{row}");
    }
    Ok(())
}

/// The author of a change reviews it from a conversation begun for that, and takes the next row there. Break: count each verdict
/// of an author as work on the row.
#[test]
fn an_authors_review_from_its_own_conversation_is_no_work_on_the_row() -> Outcome {
    let url = "https://github.com/acme/shop/pull/12";
    for (act, anew) in [(VerdictAct::Review, false), (VerdictAct::Work, true)] {
        let desk = desk(ForWhom::Every(Every::All))?;
        desk.plan(&[
            ("A", "dev-row (took; was free (developer))", "any", "open"),
            ("C", "free (developer)", "any", "open"),
        ])?;
        desk.write_as("dev-row", takes("A"))?;
        desk.write_as("dev-row", linked(url))?;
        let row = PrRow {
            url: pull(url).into(),
            row: "A".to_owned(),
            beside: Vec::new(),
        };
        desk.write_as("dev-row", row)?;
        desk.begins("dev-row", "c-1", HEARD, true)?;
        let desk = desk.later();
        desk.gives_actions("dev-row", vec!["developer/review/acme/shop#12".parse()?])?;
        let verdict = Verdict {
            subject: subject(url).into(),
            sha: Some(commit_id(&"a".repeat(40))),
            act: Some(act),
            ..verdict_of("developer", Decision::Approve)
        };
        desk.write_as("dev-row", verdict)?;
        desk.stand(&["A"], &Next::Approve(Vec::new()))?;
        assert_eq!(desk.begins_anew("C")?, anew, "{act:?}");
    }
    Ok(())
}

/// The empty conversation reads how far its rows are, and goes on with one without a take; or a link takes a free row. Break:
/// go by what the staff log says that a conversation was given alone, and the next row begins over the memory of that one.
#[test]
fn a_row_worked_on_without_a_take_is_known() -> Outcome {
    let url = "https://github.com/acme/shop/pull/12";
    for by_link in [false, true] {
        let desk = desk(ForWhom::Every(Every::All))?;
        let owner = match by_link {
            true => "free (developer)",
            false => "dev-row (took; was free (developer))",
        };
        desk.plan(&[
            ("A", owner, "any", "open"),
            ("C", "free (developer)", "any", "open"),
        ])?;
        let before = if by_link { "B" } else { "A" };
        desk.write_as("dev-row", takes(before))?;
        match by_link {
            true => desk.write_as("dev-row", leaves(before, None))?,
            false => {
                desk.co("dev-row")
                    .sum_up(desk.id(), before, "It is built.")?;
            }
        }
        desk.begins("dev-row", "c-1", HEARD, true)?;
        let desk = desk.later();
        desk.gives_actions("dev-row", vec!["developer/review/acme/shop#21".parse()?])?;
        desk.write_as("dev-row", linked(url))?;
        match by_link {
            true => {
                let mut co = desk.co("dev-row");
                let row = co.open_row(desk.id(), "A")?;
                let of = co.row_of(desk.id(), &pull(url), Some(row))?;
                assert!(matches!(of, RowOfPr::Taken(_)), "the link took no row");
            }
            false => {
                let row = PrRow {
                    url: pull(url).into(),
                    row: "A".to_owned(),
                    beside: Vec::new(),
                };
                desk.write_as("dev-row", row)?;
            }
        }
        assert_eq!(desk.over(None)?, [""; 0]);
        desk.stand(&["A"], &Next::Approve(Vec::new()))?;
        assert!(desk.begins_anew("C")?, "by a link: {by_link}");
        assert_eq!(desk.over(None)?.len(), 1, "by a link: {by_link}");
    }
    Ok(())
}

/// The row in review comes back while the conversation knows the next one alone, as an exchange leaves it. Breaks: go on with it
/// over the memory of the next one; go back where the row's conversation is not stored, or to a chat that nobody exchanges; write
/// the way back twice; tell of no row ahead while the next one waits for its conversation, or of one where nobody exchanges; count
/// it as another take; or say at the end of a turn to go on with it here.
#[test]
fn a_row_that_its_member_has_still_brings_its_conversation_back() -> Outcome {
    for (members, stored, comes_back) in [
        ("\"all\"", true, true),
        ("\"all\"", false, false),
        ("[]", true, false),
    ] {
        let build = tempfile::tempdir()?;
        let set = format!("for = {members}\nbegins = \"exchange-begins.jsonl\"\n");
        let desk = desk(ForWhom::Every(Every::All))?;
        let mut desk = desk.with_settings(build.path(), "exchange.toml", &set)?;
        let free = "free (developer)";
        desk.plan(&[("A", free, "any", "open"), ("C", free, "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        let start: Timestamp = LATER.parse()?;
        desk.go_to(start);
        assert!(!desk.begins_anew("A")?);
        desk.stand(&["A"], &Next::Approve(Vec::new()))?;
        assert!(desk.begins_anew("C")?);
        let ahead = desk.co("dev-row").row_ahead("local_dev-row")?;
        let ahead = ahead.map(|ahead| ahead.row);
        assert_eq!(ahead.as_deref(), (members != "[]").then_some("C"));
        // The content goes for that of C under the same name, or a cleared one begins.
        let next = if stored { "c-1" } else { "c-2" };
        desk.begins("dev-row", next, "2026-12-17T11:01:00+00:00", true)?;
        desk.go_to(start + Duration::from_secs(120));
        desk.staff(Change::Holds(Holds {
            at: "2026-12-17T11:01:00+00:00".parse()?,
            session: "local_dev-row".to_owned(),
            conversation: next.to_owned(),
            actions: vec![format!("developer/work/{}/C", desk.task).parse()?],
            begun: true,
            given: Vec::new(),
        }))?;
        if !stored {
            // Another chat goes on with what knew A.
            desk.begins("dev-two", "c-1", "2026-12-17T11:01:30+00:00", false)?;
        }
        let takes = || desk.store().load(&desk.task).map(|task| task.row_takes);
        let before = takes()?;
        let roster = desk.store().reading().roster()?;
        let member = roster.by_session("local_dev-row").ok_or("no member")?;
        let row = desk
            .store()
            .plan(&desk.task)?
            .named(&["A"])
            .remove(0)
            .clone();
        let row = FreeRow::of(&desk.store().load(&desk.task)?, &row);
        let left = desk.co("dev-row").left_by(member, &roster, vec![row])?;
        let (left, take) = (left.to_string(), format!("`co take {} A`", desk.task));
        assert_eq!(left.contains(&take), comes_back, "{left}");
        assert_eq!(left.contains("Go on with it"), !comes_back, "{left}");
        for _ in 0..2 {
            let back = desk.co("dev-row").has_taken(desk.id(), "A")?;
            let back = back.ok_or("it is taken")?.anew;
            assert_eq!(back, comes_back, "{members}, stored: {stored}");
        }
        let task = desk.store().load(&desk.task)?;
        let went = task.events.iter().filter_map(|event| match &event.body {
            Body::WentBack(back) => Some((back.row.as_str(), back.leaves.as_str())),
            _ => None,
        });
        let went: Vec<_> = went.collect();
        assert_eq!(went, vec![("A", "c-1"); usize::from(comes_back)]);
        assert_eq!(takes()?, before, "its take stands");
        assert_eq!(desk.over(None)?.len(), usize::from(comes_back));
    }
    Ok(())
}

/// Break: take a row that came with the next piece for work in the old conversation.
#[test]
fn a_row_that_came_with_the_next_piece_waits_with_it() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[
        ("A", free, "any", "open"),
        ("F", free, "any", "open"),
        ("G", free, "any", "open"),
    ])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    assert!(!desk.begins_anew("A")?);
    desk.ends_first()?;
    let both = Wanted {
        rows: vec!["F".to_owned(), "G".to_owned()],
        ..ahead("F")
    };
    assert!(desk.co("dev-row").take(desk.id(), both)?.anew);
    let again = |row: &str| -> Outcome<bool> {
        let took = desk.co("dev-row").has_taken(desk.id(), row)?;
        Ok(took.ok_or("it is taken")?.anew)
    };
    assert!(again("G")?, "in the old conversation");
    desk.begins("dev-row", "c-2", LATER, true)?;
    assert!(!again("G")?, "in the empty one");
    Ok(())
}

/// A row begun in an earlier conversation is taken again in this one, which is given it; it then waits for an answer, and
/// the next piece leaves this conversation.
#[test]
fn a_row_known_by_its_second_take_alone_is_summed_up_before_the_clear() -> Outcome {
    let mut desk = desk(ForWhom::Every(Every::All))?;
    let free = "free (developer)";
    desk.plan(&[("A", free, "any", "open"), ("B", free, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let start: Timestamp = LATER.parse()?;
    desk.go_to(start);
    assert!(!desk.begins_anew("A")?);
    desk.go_to(start + Duration::from_secs(30));
    desk.co("dev-row").sum_up(desk.id(), "A", "Half of it.")?;
    desk.begins("dev-row", "c-2", "2026-12-17T11:01:00+00:00", true)?;
    desk.go_to(start + Duration::from_secs(120));
    let again = desk
        .co("dev-row")
        .has_taken(desk.id(), "A")?
        .ok_or("its own")?;
    assert!(!again.anew);
    desk.gives("dev-row", &["A"])?;
    desk.go_to(start + Duration::from_secs(3600));
    desk.asks_for("dev-row", Some("A"))?;
    let asked = OpenQuestion {
        task: desk.id().clone(),
        row: Some("A".to_owned()),
        at: desk.store().now().into(),
    };
    let moves = Moves {
        questions: [asked].into(),
        ..Moves::default()
    };
    let next = Wanted {
        moves,
        ..Wanted::from("B")
    };
    assert!(desk.co("dev-row").take(desk.id(), next)?.anew);
    let due = desk.due(None)?.remove("local_dev-row").ok_or("it took B")?;
    let unsummed: Vec<&str> = due.unsummed.iter().map(|row| &*row.row).collect();
    assert_eq!(
        (unsummed, due.clears()),
        (vec!["A"], false),
        "{}",
        due.asks_summary()
    );
    Ok(())
}
