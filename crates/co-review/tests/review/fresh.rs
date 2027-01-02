//! When a member goes on in the conversation that it has, and when in that of its next piece.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    time::Duration,
};

use co_core::{
    Body,
    Build,
    Decision,
    Every,
    Finished,
    ForWhom,
    Left,
    LookLater,
    MANAGER,
    PrRow,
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
    at_rest::{
        Moves,
        OpenQuestion,
    },
    free::FreeRow,
    fresh::{
        Begins,
        Due,
        FreshStart,
        Long,
        Over,
        TookRow,
    },
    next_piece::PieceAsk::Ended,
    pr_row::RowOfPr,
    wanted::Wanted,
};
use co_store::{
    Next,
    action::Action,
    exchanges::Exchanges,
    fresh_reviews::{
        FreshLeads,
        FreshRest,
        FreshReviews,
        LastCall,
    },
    order::Subtask,
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
    task::Tasks as _,
};
use jiff::Timestamp;

use crate::fixture::{
    Desk,
    LATER,
    Outcome,
    Refused as _,
};

/// When `co` first heard of a conversation, before [`LATER`].
pub(crate) const HEARD: &str = "2026-12-17T10:30:00+00:00";
/// The rule that exchanges the chats of `members`.
fn exchanged(members: ForWhom) -> Exchanges {
    Exchanges {
        members,
        begins: "begins.jsonl".into(),
    }
}

/// When a member began an empty one, after it.
const CLEARED: &str = "2026-12-17T11:30:00+00:00";

/// A desk where the chats of `served` are exchanged, with dev-row and dev-two on the staff.
pub(crate) fn desk(served: ForWhom) -> Outcome<Desk> {
    let desk = Desk::open()?.exchanging(&served)?;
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
            asked: Vec::new(),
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

    /// The next piece of each member whose conversation is over.
    fn over(&self) -> Outcome<Vec<String>> {
        let (co, roster) = (self.co("dev-row"), Roster::of(self.store())?);
        let members = roster.members().iter();
        let next = members.map(|member| co.next_row(&roster, &member.session));
        let next = next.collect::<Result<Vec<_>, _>>()?.into_iter().flatten();
        Ok(next.map(|took| format!("took {took}")).collect())
    }

    /// The conversation that `key` runs is given the work on `rows`, as their take writes it down.
    pub(crate) fn gives(&self, key: &str, rows: &[&str]) -> Outcome {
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
    pub(crate) fn gives_actions(&self, key: &str, actions: Vec<Action>) -> Outcome {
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
pub(crate) fn takes(row: &str) -> Taken {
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
        let taken = format!("dev-row (took; was free ({role}))");
        desk.plan(&[("A", &taken, "any", "done"), ("B", &taken, "any", "open")])?;
        if known {
            desk.begins("dev-row", "c-1", HEARD, false)?;
            desk.gives("dev-row", &["A"])?;
        }
        let desk = desk.later();
        desk.write_as("dev-row", moves_on("B", "c-1"))?;
        let over = desk.over()?.len();
        assert_eq!(over, usize::from(anew), "{role}, known: {known}");
    }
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
    assert_eq!(desk.over()?, [""; 0]);
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("F"));
    assert!(desk.begins_anew("F")?);
    assert_eq!(desk.over()?, [format!("took row `F` of {}", desk.task)]);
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
    assert_eq!(desk.over()?, [""; 0], "B goes into A's request");
    desk.gives("dev-row", &["B"])?;
    desk.stand(&["A", "B"], &Next::Approve(Vec::new()))?;
    assert!(desk.begins_anew("C")?);
    let task = &desk.task;
    assert_eq!(desk.over()?, [format!("took row `C` of {task}")]);
    let fourth = desk.co("dev-row").take(desk.id(), ahead("D")).refused();
    assert!(fourth.contains("take the next row there"), "{fourth}");
    desk.begins("dev-row", "c-2", CLEARED, true)?;
    assert_eq!(desk.over()?, [""; 0], "the empty one holds C alone");
    Ok(())
}

/// The chat of a member leaves what it runs for a row that this does not know, also one that knows reviews alone; one that nobody
/// exchanges keeps its conversation. Breaks: let either go by the rule of the other.
#[test]
fn an_exchanged_chat_leaves_for_any_row_that_it_does_not_know() -> Outcome {
    let named = |name: &str| ForWhom::Members(vec![name.to_owned()]);
    let review = "developer/review/acme/shop#21";
    for (knows, begins) in [
        ("A", Begins::Anew),
        (review, Begins::Anew),
        ("B", Begins::Beside),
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
        for (whose, expected) in [
            (Some(named("dev-row")), begins),
            (Some(named("dev-two")), Begins::First),
            (None, Begins::First),
        ] {
            let exchanges = whose.map(exchanged);
            let fresh = FreshStart {
                roster: &roster,
                exchanges: exchanges.as_ref(),
            };
            let found = fresh.begins((member, &BTreeMap::new()), &next);
            assert_eq!(found, expected, "knows {knows}, {exchanges:?}");
        }
    }
    Ok(())
}

/// Dev-two goes on in an empty conversation and takes the row of dev-row, whose chat left the conversation that knows it. Breaks:
/// ask what the taker's own conversation knows, and the stored one never comes back; or take one that a chat runs still for a
/// stored one.
#[test]
fn a_first_take_is_for_the_stored_conversation_that_knows_its_row() -> Outcome {
    for (left, begins) in [(true, Begins::Anew), (false, Begins::First)] {
        let desk = desk(ForWhom::Every(Every::All))?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        desk.gives("dev-row", &["A"])?;
        if left {
            desk.begins("dev-row", "c-2", HEARD, true)?;
        }
        desk.begins("dev-two", "c-3", HEARD, true)?;
        let roster = Roster::of(desk.store())?;
        let member = roster.by_session("local_dev-two").ok_or("no member")?;
        let exchanges = exchanged(ForWhom::Every(Every::All));
        let fresh = FreshStart {
            roster: &roster,
            exchanges: Some(&exchanges),
        };
        let row = format!("{}/A", desk.task).parse()?;
        let found = fresh.begins((member, &BTreeMap::new()), &row);
        assert_eq!(found, begins, "left: {left}");
    }
    Ok(())
}

/// Dev-row goes on in an empty conversation and takes a row that the one before knows. Breaks: read the settings nowhere on the
/// way to the take; or have the take not say what it leaves, and nobody exchanges the chat.
#[test]
fn a_take_by_the_settings_waits_for_the_stored_conversation() -> Outcome {
    for (members, comes_back) in [
        (ForWhom::Every(Every::All), true),
        (ForWhom::Members(Vec::new()), false),
    ] {
        let desk = desk(members)?;
        desk.plan(&[("A", "free (developer)", "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        desk.gives("dev-row", &["A"])?;
        desk.begins("dev-row", "c-2", HEARD, true)?;
        let desk = desk.later();
        assert_eq!(desk.begins_anew("A")?, comes_back);
        let took = [format!("took row `A` of {}", desk.task)];
        let took = if comes_back { &took[..] } else { &[] };
        assert_eq!(desk.over()?, took, "comes back: {comes_back}");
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
    assert_eq!(desk.over()?, [""; 0]);
    Ok(())
}

/// Dev-row has row A, and in the conversation of something else it writes a word on that: it links the request, says that more is
/// to come, or judges its own request from a review. Breaks: take such a word for work on A, and it goes on over the memory of the
/// other piece; or leave it there where no stored conversation knows it.
#[test]
fn a_word_on_a_row_makes_no_conversation_the_one_of_that_row() -> Outcome {
    let url = "https://github.com/acme/shop/pull/12";
    let named: Body = PrRow {
        url: pull(url).into(),
        row: "A".to_owned(),
        beside: Vec::new(),
    }
    .into();
    let later: Body = LookLater {
        row: "A".to_owned(),
        requests: BTreeSet::new().into(),
        comes: "The second half.".to_owned(),
    }
    .into();
    let judged: Body = Verdict {
        subject: subject(url).into(),
        sha: Some(commit_id(&"a".repeat(40))),
        ..verdict_of("developer", Decision::Approve)
    }
    .into();
    let (work, review) = ("a row", "developer/review/acme/shop#21");
    for (word, begun_for, stored) in [
        (&named, work, false),
        (&named, work, true),
        (&later, work, true),
        (&judged, review, true),
    ] {
        let desk = desk(ForWhom::Every(Every::All))?;
        let taken = "dev-row (took; was free (developer))";
        desk.plan(&[("A", taken, "any", "open"), ("C", taken, "any", "done")])?;
        desk.write_as("dev-row", takes("A"))?;
        desk.write_as("dev-row", linked(url))?;
        desk.write_as("dev-row", named.clone())?;
        desk.write_as("dev-row", takes("C"))?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        if stored {
            desk.gives("dev-row", &["A"])?;
        }
        desk.begins("dev-row", "c-2", HEARD, true)?;
        let desk = desk.later();
        match begun_for == review {
            true => desk.gives_actions("dev-row", vec![review.parse()?])?,
            false => desk.gives("dev-row", &["C"])?,
        }
        desk.write_as("dev-row", word.clone())?;
        let took = desk.co("dev-row").has_taken(desk.id(), "A")?;
        let case = format!("{}, stored: {stored}", word.kind());
        assert!(took.ok_or("it is taken")?.anew, "{case}");
        let took = [format!("took row `A` of {}", desk.task)];
        assert_eq!(desk.over()?, took, "{case}");
    }
    Ok(())
}

/// Dev-row takes row A, clears its chat in a review and goes straight back to A. Breaks: count the take from before the clear as
/// work in the cleared conversation, and A goes on there while its own lies stored; or leave the cleared one where A has no other,
/// or where dev-row worked on A since.
#[test]
fn a_chat_cleared_in_a_review_goes_back_to_the_stored_conversation_of_its_row() -> Outcome
{
    for (stored, worked_since, anew) in [
        (true, false, true),
        (false, false, false),
        (true, true, false),
    ] {
        let mut desk = desk(ForWhom::Every(Every::All))?;
        let taken = "dev-row (took; was free (developer))";
        desk.plan(&[("A", taken, "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        let start: Timestamp = LATER.parse()?;
        desk.go_to(start);
        desk.write_as("dev-row", takes("A"))?;
        if stored {
            desk.gives("dev-row", &["A"])?;
        }
        desk.begins("dev-row", "c-2", "2026-12-17T11:01:00+00:00", true)?;
        desk.gives_actions("dev-row", vec!["developer/review/acme/shop#21".parse()?])?;
        desk.begins("dev-row", "c-3", "2026-12-17T11:02:00+00:00", true)?;
        desk.go_to(start + Duration::from_secs(180));
        if worked_since {
            let later = LookLater {
                row: "A".to_owned(),
                requests: BTreeSet::new().into(),
                comes: "The second half.".to_owned(),
            };
            desk.write_as("dev-row", later)?;
        }
        let took = desk.co("dev-row").has_taken(desk.id(), "A")?;
        let case = format!("stored: {stored}, worked since: {worked_since}");
        assert_eq!(took.ok_or("it is taken")?.anew, anew, "{case}");
    }
    Ok(())
}

/// The daemon begins a conversation for the first row of a piece alone. Break: ask only whether it was given the row itself, and
/// each row of the piece goes on in one of its own.
#[test]
fn the_rows_of_a_piece_go_on_in_one_conversation() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let taken = "dev-row (took; was free (developer))";
    let open = |row| (row, taken, "any", "open");
    desk.plan(&["A", "B", "C", "D"].map(open))?;
    let joins = |row: &str, first: &str| Taken {
        said: TakeSaid {
            joins: Some(first.to_owned()),
            ..TakeSaid::default()
        },
        ..takes(row)
    };
    for take in [takes("A"), joins("B", "A"), joins("C", "B"), takes("D")] {
        desk.write_as("dev-row", take)?;
    }
    desk.begins("dev-row", "c-1", HEARD, true)?;
    let desk = desk.later();
    desk.gives("dev-row", &["A"])?;
    for (row, anew, others) in [
        ("B", false, &["A", "C"][..]),
        ("C", false, &["A", "B"]),
        ("D", true, &[]),
    ] {
        let took = desk.co("dev-row").has_taken(desk.id(), row)?;
        let took = took.ok_or("it is taken")?;
        assert_eq!(took.anew, anew, "{row}");
        let joined: Vec<&str> = took.joined.iter().map(|row| row.id()).collect();
        assert_eq!(joined, others, "the rest of the piece of {row}");
    }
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
    let judged = |author: &str| -> Outcome<bool> {
        let mut desk = desk(ForWhom::Every(Every::All))?;
        let taken = "dev-row (took; was free (developer))";
        let free = "free (developer)";
        desk.plan(&[("A", taken, "any", "open"), ("B", free, "any", "open")])?;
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
        desk.stand(&["A"], &Next::Approve(Vec::new()))?;
        desk.begins_anew("B")
    };
    assert!(judged("dev-row")?);
    assert!(!judged("dev-two")?);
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
            ("C", "free (developer)", "any", "open"),
        ])?;
        desk.stand(&["A", "B"], &Next::Approve(Vec::new()))?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        desk.go_to(LATER.parse()?);
        desk.write_as("dev-row", takes("A"))?;
        desk.write_as("dev-row", takes("B"))?;
        Ok(desk)
    };
    let start: Timestamp = LATER.parse()?;
    let after = |seconds: u64| start + Duration::from_secs(seconds);
    let mut desk = desk_at_b()?;
    desk.begins("dev-row", "c-2", "2026-12-17T11:01:00+00:00", true)?;
    assert_eq!(desk.over()?, [""; 0], "it goes on with B");
    desk.go_to(after(120));
    assert!(desk.begins_anew("C")?);

    let mut desk = desk_at_b()?;
    desk.go_to(after(30));
    desk.co("dev-row").sum_up(desk.id(), "B", "It is built.")?;
    desk.begins("dev-row", "c-3", "2026-12-17T11:01:00+00:00", true)?;
    desk.go_to(after(120));
    assert!(!desk.begins_anew("C")?, "it did nothing for B");
    Ok(())
}

/// A next piece that its member lets go again is none to begin with, and another may be taken in its place; one that the
/// owner's word puts it on is none either. Breaks: keep the piece once it was taken; or end it at any take.
#[test]
fn a_next_piece_let_go_ends_no_conversation() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    let taken = "dev-row (took; was free (developer))";
    desk.plan(&[("A", taken, "any", "open"), ("B", taken, "any", "open")])?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    desk.write_as("dev-row", takes("A"))?;
    desk.write_as("dev-row", moves_on("B", "c-1"))?;
    let task = &desk.task;
    assert_eq!(desk.over()?, [format!("took row `B` of {task}")]);
    desk.write_as("dev-row", leaves("B", None))?;
    assert_eq!(desk.over()?, [""; 0]);
    let by_word = Taken {
        word: Some("W-0001".parse()?),
        ..takes("B")
    };
    desk.write_as("dev-row", by_word)?;
    assert_eq!(desk.over()?, [""; 0], "A may be in work");
    Ok(())
}

/// A next piece that a team lead drops, ends or takes back before the turn is over is nobody's next one: the chat stays in its
/// conversation, a row taken with it goes on there, and another piece may be taken. Break: go by the member's own let-go alone.
#[test]
fn a_next_piece_that_a_lead_ends_ends_no_conversation() -> Outcome {
    let (free, taken) = ("free (developer)", "dev-row (took; was free (developer))");
    for (owner, state, back) in [
        (taken, "dropped", false),
        (taken, "done", false),
        (free, "open", true),
    ] {
        let desk = desk(ForWhom::Every(Every::All))?;
        desk.hire("lead", TEAM_LEAD, "claude")?;
        let plan = |desk: &Desk, owner, state| {
            desk.plan(&[
                ("A", taken, "any", "open"),
                ("B", owner, "any", state),
                ("C", free, "any", "open"),
                ("G", taken, "any", "open"),
            ])
        };
        let joined_anew = |desk: &Desk| -> Outcome<bool> {
            let took = desk.co("dev-row").has_taken(desk.id(), "G")?;
            Ok(took.ok_or("it is taken")?.anew)
        };
        plan(&desk, taken, "open")?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        let desk = desk.later();
        desk.write_as("dev-row", takes("A"))?;
        desk.write_as("dev-row", moves_on("B", "c-1"))?;
        let said = TakeSaid {
            joins: Some("B".to_owned()),
            ..TakeSaid::default()
        };
        desk.write_as("dev-row", Taken { said, ..takes("G") })?;
        assert_eq!(desk.over()?, [format!("took row `B` of {}", desk.task)]);
        assert!(joined_anew(&desk)?, "it goes along with its first row");
        match back {
            true => desk.write_as("lead", leaves("B", None))?,
            false => {
                let dropped = (state == "dropped").then_some("it moves on");
                desk.logs_end("lead", "B", dropped)?;
            }
        }
        plan(&desk, owner, state)?;
        assert_eq!(desk.over()?, [""; 0], "{owner}, {state}");
        assert!(!joined_anew(&desk)?, "{owner}, {state}");
        desk.stand(&["A", "G"], &Next::Approve(Vec::new()))?;
        assert!(desk.begins_anew("C")?, "{owner}, {state}");
        assert_eq!(desk.over()?, [format!("took row `C` of {}", desk.task)]);
    }
    Ok(())
}

/// Breaks: end a team lead's conversation at the bound itself, in the middle of a review; end a developer's
/// by the same rule; or send the lead to a note that it never wrote.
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
    assert_eq!(desk.over()?.len(), 1);
    let again = || -> Outcome<bool> {
        let took = desk.co("dev-row").has_taken(desk.id(), "F")?;
        Ok(took.ok_or("it is taken")?.anew)
    };
    assert!(again()?, "in the old conversation");
    desk.begins("dev-row", "c-2", LATER, true)?;
    assert!(!again()?, "in the empty one");
    desk.begins("dev-row", "c-1", "2026-12-17T12:30:00+00:00", false)?;
    assert!(again()?, "in the old one, which does not know it");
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

/// The author of a change reviews it from a conversation begun for that, and takes the next row. Break: go by the rows alone that
/// the conversation was given, or pass the review over where nothing says what it was given, and the next one begins over the
/// memory of the review.
#[test]
fn the_next_row_after_an_authors_review_begins_anew() -> Outcome {
    let url = "https://github.com/acme/shop/pull/12";
    for given in [true, false] {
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
        if given {
            desk.gives_actions(
                "dev-row",
                vec!["developer/review/acme/shop#12".parse()?],
            )?;
        }
        let verdict = Verdict {
            subject: subject(url).into(),
            sha: Some(commit_id(&"a".repeat(40))),
            act: Some(VerdictAct::Review),
            ..verdict_of("developer", Decision::Approve)
        };
        desk.write_as("dev-row", verdict)?;
        desk.stand(&["A"], &Next::Approve(Vec::new()))?;
        assert!(desk.begins_anew("C")?, "given: {given}");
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
        assert_eq!(desk.over()?, [""; 0]);
        desk.stand(&["A"], &Next::Approve(Vec::new()))?;
        assert!(desk.begins_anew("C")?, "by a link: {by_link}");
        assert_eq!(desk.over()?.len(), 1, "by a link: {by_link}");
    }
    Ok(())
}

/// The row in review comes back while the conversation knows the next one alone, as an exchange leaves it. Breaks: go on with it
/// over the memory of the next one, also where its own is stored nowhere; move a chat that nobody exchanges; write the way back
/// twice; tell of no row ahead while the next one waits for its conversation, or of one where nobody exchanges; count
/// it as another take; or say at the end of a turn to go on with it here.
#[test]
fn a_row_that_its_member_has_still_brings_its_conversation_back() -> Outcome {
    for (members, stored, comes_back) in [
        (ForWhom::Every(Every::All), true, true),
        (ForWhom::Every(Every::All), false, true),
        (ForWhom::Members(Vec::new()), true, false),
    ] {
        let mut desk = desk(members)?;
        let free = "free (developer)";
        desk.plan(&[("A", free, "any", "open"), ("C", free, "any", "open")])?;
        desk.begins("dev-row", "c-1", HEARD, false)?;
        let start: Timestamp = LATER.parse()?;
        desk.go_to(start);
        assert!(!desk.begins_anew("A")?);
        desk.stand(&["A"], &Next::Approve(Vec::new()))?;
        assert_eq!(desk.begins_anew("C")?, comes_back);
        let expected: &[&str] = if comes_back { &["C"] } else { &[] };
        let over = expected
            .iter()
            .map(|row| format!("took row `{row}` of {}", desk.task));
        assert_eq!(desk.over()?, over.collect::<Vec<_>>());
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
        let row = desk.store().plan(&desk.task)?.named(&["A"]).remove(0);
        let row = FreeRow::of(&desk.store().load(&desk.task)?, &row);
        let left = desk.co("dev-row").left_by(member, &roster, vec![row])?;
        let (left, take) = (left.to_string(), format!("`co take {} A`", desk.task));
        assert_eq!(left.contains(&take), comes_back, "{left}");
        assert_eq!(left.contains("Go on with it"), !comes_back, "{left}");
        for _ in 0..2 {
            let back = desk.co("dev-row").has_taken(desk.id(), "A")?;
            let back = back.ok_or("it is taken")?.anew;
            assert_eq!(back, comes_back, "stored: {stored}");
        }
        let task = desk.store().load(&desk.task)?;
        let went = task.events.iter().filter_map(|event| match &event.body {
            Body::WentBack(back) => Some((back.row.as_str(), back.leaves.as_str())),
            _ => None,
        });
        let went: Vec<_> = went.collect();
        assert_eq!(went, vec![("A", next); usize::from(comes_back)]);
        assert_eq!(takes()?, before, "its take stands");
        assert_eq!(desk.over()?.len(), usize::from(comes_back));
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

/// Breaks: take a missing file for a rule; pass over an unknown key, those of earlier versions too.
#[test]
fn the_settings_say_when_a_summary_is_asked_for_and_how_long_a_lead_goes_on() -> Outcome {
    let build = tempfile::tempdir()?;
    let read = || FreshReviews::of(&Build::at(build.path().to_owned()));
    let write = |text: &str| fs::write(build.path().join("fresh.toml"), text);
    assert_eq!(read()?, None);
    let good = "[rest]\nover = 100000\ncached = \"1h\"\nsummed_before = \"10m\"\n[leads]\nover = 200000\n";
    let rule = FreshReviews {
        rest: Some(FreshRest {
            over: 100_000,
            cached: Duration::from_secs(3600),
            summed_before: Some(Duration::from_secs(600)),
        }),
        leads: Some(FreshLeads { over: 200_000 }),
    };
    write(good)?;
    assert_eq!(read()?, Some(rule));
    // Asked for an hour before, a summary would follow each turn.
    for (part, bad) in [
        ("1h", "soon"),
        ("cached", "kept"),
        ("cached = \"1h\"\n", ""),
        ("10m", "1h"),
        ("[leads]", "[lead]"),
        ("[rest]", "after = 7\n[rest]"),
    ] {
        write(&good.replace(part, bad))?;
        read().expect_err(bad);
    }
    Ok(())
}

/// Breaks: end a conversation by the reviews given in it, whoever's chat is exchanged.
#[test]
fn reviews_end_no_conversation() -> Outcome {
    let desk = desk(ForWhom::Every(Every::All))?;
    desk.begins("dev-row", "c-1", HEARD, false)?;
    let desk = desk.later();
    for request in 21..41 {
        desk.judges("dev-row", request, "a")?;
    }
    assert_eq!(desk.over()?, [""; 0]);
    Ok(())
}

/// Breaks: leave a team lead's asks, what it owes or its holds out of the text that opens its next conversation; or let a review
/// under way hold a member's next piece.
#[test]
fn the_next_conversation_hears_what_is_open() -> Outcome {
    let left = LeftOpen {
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
        reviews: false,
    };
    let long = Over::Long(Long {
        since: HEARD.parse()?,
        tokens: 200_001,
    });
    let begins = Due::from(long)
        .leaving(left.clone())
        .ok_or("no review")?
        .begins();
    for told in [
        "answered yet: M-200007.",
        "see M-200007",
        "\nM-200009 from aide-1:\n> Which bolts?",
    ] {
        assert!(begins.contains(told), "{begins}");
    }
    let took = Over::Took(TookRow {
        row: "T-0001/A".parse()?,
        at: HEARD.parse()?,
    });
    let left = LeftOpen {
        reviews: true,
        ..left
    };
    assert!(Due::from(took).leaving(left).is_some());
    Ok(())
}
