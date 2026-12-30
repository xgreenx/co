//! The piece of work a member hears of as a turn ends: its own rows first, then the free ones, each once a day.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    time::Duration,
};

use co_core::{
    At,
    Every,
    ForWhom,
    Moved,
    Orbit,
    Paused,
    PrLinked,
    PrRow,
    PrState,
    RowMoved,
    StaffLimits,
    TakeSaid,
};
use co_fixtures::{
    orders::Orders as _,
    pr,
    tasks::{
        AT,
        pull,
    },
};
use co_ledger::stages::{
    Stages,
    Standing,
};
use co_messages::messages::mailroom::OpenAsk;
use co_review::{
    at_rest::{
        Moves,
        OpenQuestion,
    },
    at_work::SENT_BACK,
    leave::Leaving,
    next_piece::{
        Looking,
        NextPiece,
        OnTheWay,
        PieceAsk,
    },
    untaken::OfferedRow,
    wanted::Wanted,
};
use co_store::{
    Need,
    Needed,
    Requested,
    RowRequest,
    RowState,
    Stands,
    Stood,
    Wait,
    What,
    order::Subtask,
    roster::{
        Change,
        Member,
        Roster,
    },
    task::Tasks as _,
};
use co_sys::Used;
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::fixture::{
    Desk,
    Outcome,
};

use PieceAsk::{
    Ended,
    KeptGoing,
};

/// A desk with dev-row and dev-two on the staff, whom the company names next pieces to.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    for key in ["dev-row", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    Ok(desk.naming(ForWhom::Every(Every::All)))
}

/// What beside the plan tells a member's next piece.
#[derive(Default)]
struct Beside {
    moves: Moves,
    on_the_way: OnTheWay,
    /// The member never gets the answer.
    unheard: bool,
}

impl Desk {
    /// The piece named to the member `name` that asks `ask` now, `beside` the plan.
    fn piece_beside(
        &self,
        name: &str,
        ask: PieceAsk,
        beside: &Beside,
    ) -> Outcome<Option<NextPiece>> {
        let roster = Roster::of(self.store())?;
        let member = roster
            .by_session(&format!("local_{name}"))
            .ok_or("no member")?;
        let looking = Looking {
            member,
            ask,
            moves: &beside.moves,
            on_the_way: &beside.on_the_way,
            now: self.store().now(),
        };
        let mut co = self.co(name);
        let piece = co.next_piece(&looking)?;
        if let Some(piece) = piece.as_ref().filter(|_| !beside.unheard) {
            co.piece_reached(&piece.given(member))?;
        }
        Ok(piece)
    }

    /// The id of the row named to the member `name` that asks `ask` now.
    pub(crate) fn piece(&self, name: &str, ask: PieceAsk) -> Outcome<Option<String>> {
        let piece = self.piece_beside(name, ask, &Beside::default())?;
        Ok(piece.map(|piece| piece.free.row.id().to_owned()))
    }
}

/// Break: name a second free row on the turn that the first one kept going, and one turn runs through all twenty.
#[test]
fn a_member_that_takes_none_of_many_free_rows_goes_on_once() -> Outcome {
    let desk = desk()?;
    let ids: Vec<String> = (1..=20).map(|number| format!("R{number}")).collect();
    let rows: Vec<_> = ids
        .iter()
        .map(|id| (id.as_str(), "free (developer)", "any", "open"))
        .collect();
    desk.plan(&rows)?;
    let first = desk
        .piece_beside("dev-row", Ended, &Beside::default())?
        .ok_or("none")?;
    assert_eq!(
        first.to_string(),
        format!(
            "You are free: you have nothing open.\nYour next piece, which nothing holds: `co take {task} R1`: Work\nGo on \
             with it now. If it can't start, tell your team lead what it waits for and end the turn: it is not named again \
             today. {SENT_BACK}",
            task = desk.task
        )
    );
    assert_eq!(desk.piece("dev-row", KeptGoing)?, None);
    Ok(())
}

/// Breaks: hold a member to a piece that waits for another, for its own open request; or name it without what it waits for.
#[test]
fn who_holds_a_piece_that_waits_takes_the_one_it_waits_for() -> Outcome {
    let desk = desk()?;
    let plan = "| row | owner | files | after | points | state |\n|---|---|---|---|---|---|\n\
                | A. bake | dev-row (took; was free (developer)) | a.rs | B | 1 | open |\n\
                | B. mix | free (developer) | b.rs | | 1 | open |\n";
    fs::write(desk.path("plan.md"), plan)?;
    for stands in [Requested::Draft, Requested::InLine] {
        let requests = [RowRequest {
            pr: pull(pr!(21)),
            stands,
        }];
        let need = Need {
            text: "B".to_owned(),
            what: What::Row {
                task: None,
                id: "B".to_owned(),
            },
        };
        let state = RowState::Waits {
            wait: Wait::For(vec![Needed {
                need,
                stands: Stands::Open,
            }]),
            by: Some("dev-row"),
        };
        let stood = Stood::of(&state, &requests, None, None);
        let subtask = Subtask {
            task: desk.id().clone(),
            row: "A".to_owned(),
        };
        let told = Standing::of(&stood, &requests, None, None);
        *desk.stages.0.borrow_mut() = Some(Stages {
            rows: BTreeMap::from([(subtask, told)]),
            failed: None,
            before: BTreeMap::new(),
            at: Some("2026-12-26T00:00:00+00:00".parse()?),
        });
        let beside = Beside {
            unheard: true,
            ..Beside::default()
        };
        let piece = desk
            .piece_beside("dev-row", Ended, &beside)?
            .ok_or("none")?;
        let says = piece.to_string();
        let free = "You are free: your open piece waits for others (A for `B`).\n";
        assert!(
            says.starts_with(free) && piece.free.row.id() == "B",
            "{says}"
        );
    }
    let wanted = Wanted {
        rows: vec!["B".to_owned()],
        said: TakeSaid {
            alone: Some("the test's".to_owned()),
            ..TakeSaid::default()
        },
        points: Vec::new(),
        moves: Moves::default(),
    };
    let took = desk.co("dev-row").take(desk.id(), wanted)?;
    assert_eq!(took.row.id(), "B");
    Ok(())
}

/// Break: name the free row to who was put to rest.
#[test]
fn who_was_put_to_rest_is_named_no_piece() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "free (developer)", "any", "open")])?;
    let now = desk.store().now();
    let rest = Roster::of(desk.store())?.put_to_rest(
        "dev-row",
        "local_lead",
        "a test",
        now,
        &StaffLimits::default(),
    )?;
    desk.staff(rest)?;
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    let called = Roster::of(desk.store())?.call("dev-row", "local_lead", now)?;
    desk.staff(called)?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("A"));
    Ok(())
}

/// Breaks: end the turn though the piece was taken up, or name a row whose pull request is open.
#[test]
fn a_piece_taken_up_makes_place_for_the_next_one() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
        ("F", "free (developer)", "any", "open"),
    ])?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("A"));
    assert_eq!(desk.piece("dev-row", KeptGoing)?, None, "A is not begun");
    desk.linked_to(&desk.task, pr!(21))?;
    assert_eq!(
        desk.piece("dev-row", KeptGoing)?,
        None,
        "the link names none of the two"
    );
    let (task, mut co) = (desk.task.parse()?, desk.co("dev-row"));
    co.take(&task, alone("A", Moves::default()))?;
    let begun = co.open_row(&task, "A")?;
    co.row_of(&task, &pull(pr!(21)), Some(begun))?;
    assert_eq!(desk.piece("dev-row", KeptGoing)?.as_deref(), Some("B"));
    desk.plan(&[
        ("B", "dev-row", "any", "waiting"),
        ("F", "free (developer)", "any", "open"),
    ])?;
    assert_eq!(desk.piece("dev-row", KeptGoing)?.as_deref(), Some("F"));
    Ok(())
}

/// Break: sort a row that names another member beside the free ones, and it is taken from that member too early.
#[test]
fn a_row_that_names_another_comes_after_the_free_ones() -> Outcome {
    let desk = desk()?;
    let rows = [
        ("B", "dev-two", "any", "open"),
        ("F", "free (developer)", "any", "open"),
    ];
    desk.plan(&rows)?;
    let named = |desk: &Desk| -> Outcome<Vec<Option<String>>> {
        (0..3).map(|_| desk.piece("dev-row", Ended)).collect()
    };
    let [f, b] = ["F", "B"].map(|id| Some(id.to_owned()));
    assert_eq!(named(&desk)?, [f.clone(), None, None]);
    let desk = self::desk()?.sharing();
    desk.plan(&rows)?;
    assert_eq!(named(&desk)?, [f, b, None]);
    Ok(())
}

/// Breaks: read the record without its member or its time, or leave it unwritten.
#[test]
fn a_piece_is_named_once_a_day_to_each_member() -> Outcome {
    let mut desk = desk()?.later();
    desk.plan(&[("F", "free (developer)", "any", "open")])?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("F"));
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    desk.go_to(desk.store().now() + SignedDuration::from_mins(11));
    assert_eq!(desk.piece("dev-two", Ended)?.as_deref(), Some("F"));
    desk.go_to(desk.store().now() + SignedDuration::from_hours(25));
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("F"));
    Ok(())
}

/// Break: write the record with the look, and a piece whose member hung up is lost to it for a day.
#[test]
fn a_piece_that_never_reached_its_member_is_named_again() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-row", "any", "open")])?;
    let unheard = Beside {
        unheard: true,
        ..Beside::default()
    };
    let lost = desk
        .piece_beside("dev-row", Ended, &unheard)?
        .ok_or("none")?;
    assert_eq!(
        desk.piece("dev-row", Ended)?.as_deref(),
        Some(lost.free.row.id())
    );
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    Ok(())
}

/// Breaks: name what is on its way to dev-row, and two turns that end at once go for one row; or leave it out for good, and
/// dev-two rests beside a free row.
#[test]
fn a_row_that_somebody_else_hears_of_is_named_once_their_time_is_over() -> Outcome {
    let mut desk = desk()?.later();
    desk.plan(&[
        ("F", "free (developer)", "any", "open"),
        ("G", "free (developer)", "any", "open"),
    ])?;
    let unheard = Beside {
        unheard: true,
        ..Beside::default()
    };
    let piece = desk
        .piece_beside("dev-row", Ended, &unheard)?
        .ok_or("none")?;
    let mut second = Beside::default();
    let roster = Roster::of(desk.store())?;
    let member = roster.by_session("local_dev-row").ok_or("no member")?;
    second
        .on_the_way
        .add(piece.given(member), desk.store().now());
    let hears = |desk: &Desk| -> Outcome<Option<String>> {
        let piece = desk.piece_beside("dev-two", Ended, &second)?;
        Ok(piece.map(|piece| piece.free.row.id().to_owned()))
    };
    assert_eq!(hears(&desk)?.as_deref(), Some("G"));
    assert_eq!(hears(&desk)?, None, "dev-row has time to take F");
    desk.go_to(desk.store().now() + SignedDuration::from_mins(4));
    assert_eq!(hears(&desk)?.as_deref(), Some("F"));
    Ok(())
}

/// The end of a turn after which nothing changed reads no file of the tasks. Breaks: load the log of the piece's task; read
/// the steps or the order of the rows at each ask.
#[test]
fn a_piece_is_named_again_without_a_read_of_the_tasks() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("F", "free (developer)", "any", "open")])?;
    let beside = Beside::default();
    let named = || -> Outcome<(bool, u64)> {
        let roster = desk.store().reading().roster()?;
        let member = roster.by_session("local_dev-row").ok_or("no member")?;
        let looking = Looking {
            member,
            ask: Ended,
            moves: &beside.moves,
            on_the_way: &beside.on_the_way,
            now: desk.store().now(),
        };
        let co = desk.co("dev-row");
        let before = Used::so_far().files;
        let piece = co.next_piece(&looking)?;
        Ok((piece.is_some(), Used::so_far().files - before))
    };
    named()?;
    assert_eq!(named()?, (true, 0));
    Ok(())
}

/// Break: name the first free row to both, and one of them is refused it.
#[test]
fn two_members_that_rest_at_once_hear_of_two_rows() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("F", "free (developer)", "any", "open"),
        ("G", "free (developer)", "any", "open"),
    ])?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("F"));
    assert_eq!(desk.piece("dev-two", Ended)?.as_deref(), Some("G"));
    Ok(())
}

/// Breaks: put a free row before the member's own, or give one to a member whose own rows wait for a run.
#[test]
fn an_own_row_comes_before_a_free_one() -> Outcome {
    let desk = desk()?;
    let rows = [
        ("F", "free (developer)", "any", "open"),
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
    ];
    let named = |beside: &Beside| -> Outcome<Option<String>> {
        let piece = desk.piece_beside("dev-row", Ended, beside)?;
        Ok(piece.map(|piece| piece.free.row.id().to_owned()))
    };
    desk.plan(&rows)?;
    let running = Beside {
        moves: Moves {
            runs: BTreeSet::from([(desk.id().clone(), None)]),
            ..Moves::default()
        },
        ..Beside::default()
    };
    assert_eq!(named(&running)?, None, "its own rows wait for the run");
    assert_eq!(named(&Beside::default())?.as_deref(), Some("A"));
    Ok(())
}

/// Break: name nothing while a run for one row goes on, and a row beside it that a review sent back stays unsaid.
#[test]
fn a_run_for_one_row_hides_only_what_is_not_begun() -> Outcome {
    let desk = desk()?;
    let taken = "dev-row (took; was free (developer))";
    let beside = Beside {
        moves: Moves {
            runs: BTreeSet::from([(desk.id().clone(), Some("A".to_owned()))]),
            ..Moves::default()
        },
        ..Beside::default()
    };
    for (second, expected) in [(taken, Some("B")), ("dev-row", None)] {
        desk.plan(&[
            ("A", taken, "any", "open"),
            ("B", second, "any", "open"),
            ("F", "free (developer)", "any", "open"),
        ])?;
        let piece = desk.piece_beside("dev-row", Ended, &beside)?;
        let named = piece.map(|piece| piece.free.row.id().to_owned());
        assert_eq!(named.as_deref(), expected, "{second}");
    }
    Ok(())
}

/// By the plan a row waits for another one, or for a run: the first frees its member after as long as the times say, the
/// second never. Breaks: let either free it at once; or let the time free it from its own run.
#[test]
fn a_row_that_waits_by_the_plan_keeps_its_member_for_a_while() -> Outcome {
    for (waits, minutes, expected) in [
        ("`C`", 14, None),
        ("`C`", 16, Some("B")),
        ("`run 128`", 16, None),
    ] {
        let case = format!("{waits} after {minutes} minutes");
        let mut desk = desk()?;
        let free = "free (developer)";
        desk.plan(&[
            ("A", free, "any", "open"),
            ("B", free, "any", "open"),
            ("C", "dev-two", "any", "open"),
        ])?;
        desk.co("dev-row")
            .take(desk.id(), alone("A", Moves::default()))?;
        let plan = desk.file("plan.md");
        let plan = plan.replacen("| any |", &format!("| {waits} |"), 1);
        fs::write(desk.path("plan.md"), plan)?;
        desk.go_to(AT.parse::<Timestamp>()? + Duration::from_secs(minutes * 60));
        let named = desk.piece("dev-row", Ended)?;
        assert_eq!(named.as_deref(), expected, "{case}");
        let took = desk
            .co("dev-row")
            .take(desk.id(), alone("B", Moves::default()));
        assert_eq!(took.is_ok(), expected.is_some(), "{case}");
    }
    Ok(())
}

/// A member writes a row for 20 minutes, then its plan has it wait for another one. Break: count the wait from the take,
/// and the member is free at once.
#[test]
fn a_wait_that_the_plan_gets_later_counts_from_its_own_beginning() -> Outcome {
    let start: Timestamp = AT.parse()?;
    let after = |minutes: u64| start + Duration::from_secs(minutes * 60);
    for (minutes, free) in [(21, false), (34, false), (36, true)] {
        let mut desk = desk()?;
        let owner = "free (developer)";
        desk.plan(&[
            ("A", owner, "any", "open"),
            ("B", owner, "any", "open"),
            ("C", "dev-two", "any", "open"),
        ])?;
        desk.co("dev-row")
            .take(desk.id(), alone("A", Moves::default()))?;
        let plan = desk.file("plan.md").replacen("| any |", "| `C` |", 1);
        fs::write(desk.path("plan.md"), plan)?;
        desk.waits_since("A", after(20))?;
        desk.go_to(after(minutes));
        let took = desk
            .co("dev-row")
            .take(desk.id(), alone("B", Moves::default()));
        assert_eq!(took.is_ok(), free, "after {minutes} minutes");
    }
    Ok(())
}

/// Until when a member stays with a row it asked about, and with one that waits by its plan. Breaks: leave one of the two
/// out; tell of a run, which ends by itself; or of a wait that is over.
#[test]
fn the_end_of_each_wait_is_told() -> Outcome {
    let start: Timestamp = AT.parse()?;
    let after = |minutes: u64| start + Duration::from_secs(minutes * 60);
    let ends = |minutes: u64, asked: bool, runs: bool| -> Outcome<Vec<Timestamp>> {
        let mut desk = desk()?;
        desk.plan(&[("A", "free (developer)", "any", "open")])?;
        desk.co("dev-row").take(desk.id(), "A")?;
        let row = Some("A".to_owned());
        let question = OpenQuestion {
            task: desk.id().clone(),
            row: row.clone(),
            at: start.into(),
        };
        let moves = Moves {
            questions: asked.then_some(question).into_iter().collect(),
            runs: runs.then(|| (desk.id().clone(), row)).into_iter().collect(),
            ..Moves::default()
        };
        desk.moved_by("dev-row", moves)?;
        desk.go_to(after(minutes));
        let told = desk.co("dev-row").waits_end(&Roster::of(desk.store())?)?;
        assert_eq!(told.at, after(minutes));
        Ok(told.ends.into_iter().map(|(end, _)| end).collect())
    };
    assert_eq!(ends(5, true, false)?, [after(15)]);
    assert_eq!(ends(16, true, false)?, []);
    assert_eq!(ends(5, true, true)?, [], "the run keeps it");
    assert_eq!(ends(5, false, false)?, []);

    let mut desk = desk()?;
    desk.plan(&[
        ("A", "free (developer)", "any", "open"),
        ("C", "dev-two", "any", "open"),
    ])?;
    desk.co("dev-row")
        .take(desk.id(), alone("A", Moves::default()))?;
    let plan = desk.file("plan.md").replacen("| any |", "| `C` |", 1);
    fs::write(desk.path("plan.md"), plan)?;
    desk.waits_since("A", after(3))?;
    desk.go_to(after(5));
    let told = desk.co("dev-row").waits_end(&Roster::of(desk.store())?)?;
    let member = "local_dev-row".to_owned();
    assert_eq!(told.ends, BTreeSet::from([(after(18), member)]));
    Ok(())
}

/// Breaks: name a row whose member has long waited for an answer about it; or let an ask from before the take, or one that
/// is answered, keep it silent.
#[test]
fn a_taken_row_is_not_named_while_its_member_waits_for_an_answer() -> Outcome {
    let mut desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
    ])?;
    desk.co("dev-row").take(desk.id(), "A")?;
    let take = desk.store().load(&desk.task)?.row_takes["A"].at;
    desk = desk.later();
    let second = Duration::from_secs(1);
    let about: Subtask = format!("{}/A", desk.task).parse()?;
    let named =
        |ask: PieceAsk, asked: Option<At>, unheard: bool| -> Outcome<Option<String>> {
            let beside = Beside {
                moves: Moves {
                    asks: asked
                        .map(|at| open_ask(at, Some(&about)))
                        .transpose()?
                        .into_iter()
                        .collect(),
                    ..Moves::default()
                },
                unheard,
                ..Beside::default()
            };
            let piece = desk.piece_beside("dev-row", ask, &beside)?;
            Ok(piece.map(|piece| piece.free.row.id().to_owned()))
        };
    assert_eq!(named(Ended, None, true)?.as_deref(), Some("A"));
    assert_eq!(
        named(Ended, Some(take + second), true)?.as_deref(),
        Some("B")
    );
    assert_eq!(
        named(Ended, Some(take - second), false)?.as_deref(),
        Some("A")
    );
    let next = named(KeptGoing, Some(take + second), false)?;
    assert_eq!(
        next.as_deref(),
        Some("B"),
        "it asked what holds A, and goes on"
    );
    Ok(())
}

/// A take of `row` without another beside it, by a member whose rows `moves` goes on with.
fn alone(row: &str, moves: Moves) -> Wanted {
    Wanted {
        said: TakeSaid {
            alone: Some("one at a time".to_owned()),
            ..TakeSaid::default()
        },
        moves,
        ..Wanted::from(row)
    }
}

/// An ask of `at`, about the row `about`.
fn open_ask(at: At, about: Option<&Subtask>) -> Outcome<OpenAsk> {
    Ok(OpenAsk {
        id: "M-0007".parse()?,
        at,
        about: about.cloned(),
    })
}

/// What a turn's end names, `co take` lists and gives; what it refuses, neither names. A begun row keeps its member from
/// another one, a run for it too, but for one that has waited for an answer or a question about it for as long as the times
/// say. Breaks: let a wait free its member at once, or never; let a run free its member; count an ask or a question for another row, or an ask that tells none, as one for this
/// row; count none of them for it; or let the three answer by rules of their own.
#[test]
fn who_waits_for_an_answer_is_named_the_row_that_a_take_gives() -> Outcome {
    let row = |desk: &Desk, id: &str| -> Outcome<Subtask> {
        Ok(format!("{}/{id}", desk.task).parse()?)
    };
    let after = |desk: &Desk| -> Outcome<At> {
        Ok(desk.store().load(&desk.task)?.row_takes["A"].at + Duration::from_secs(1))
    };
    let question = |desk: &Desk, of: Option<&str>| -> Outcome<Moves> {
        Ok(Moves {
            questions: BTreeSet::from([OpenQuestion {
                task: desk.id().clone(),
                row: of.map(str::to_owned),
                at: after(desk)?,
            }]),
            ..Moves::default()
        })
    };
    let runs = |desk: &Desk, of: Option<&str>| Moves {
        runs: BTreeSet::from([(desk.id().clone(), of.map(str::to_owned))]),
        ..Moves::default()
    };
    let asks = |ask: OpenAsk| Moves {
        asks: BTreeSet::from([ask]),
        ..Moves::default()
    };
    type Waits<'a> = &'a dyn Fn(&Desk) -> Outcome<Moves>;
    // What waits, why its member is free, and what a refused take says beside the row in work.
    let cases: [(Waits<'_>, Result<&str, &str>); 9] = [
        (&|_| Ok(Moves::default()), Err("")),
        (
            &|desk| Ok(asks(open_ask(after(desk)?, Some(&row(desk, "A")?))?)),
            Ok("the answer to M-0007"),
        ),
        (
            &|desk| Ok(asks(open_ask(after(desk)?, Some(&row(desk, "B")?))?)),
            Err(""),
        ),
        (
            &|desk| Ok(asks(open_ask(after(desk)?, None)?)),
            Err("M-0007 waits for an answer and tells no row"),
        ),
        (&|desk| question(desk, Some("A")), Ok("a question of yours")),
        (&|desk| question(desk, None), Ok("a question of yours")),
        (&|desk| Ok(runs(desk, Some("A"))), Err("")),
        (&|desk| Ok(runs(desk, None)), Err("")),
        (&|desk| question(desk, Some("B")), Err("")),
    ];
    // Both rows are free, or the plan means them for the member; and it waits for less than the times say, or for longer.
    let places = [
        ("free (developer)", 10),
        ("free (developer)", 20),
        ("dev-row", 10),
        ("dev-row", 20),
    ];
    for (owner, minutes) in places {
        for (number, (waits, expected)) in cases.iter().enumerate() {
            let case = format!("case {number}, for {owner}, after {minutes} minutes");
            let expected = match expected {
                Ok(_) if minutes < 15 => &Err(""),
                expected => expected,
            };
            let mut desk = desk()?;
            desk.plan(&[("A", owner, "any", "open"), ("B", owner, "any", "open")])?;
            desk.co("dev-row")
                .take(desk.id(), alone("A", Moves::default()))?;
            desk.go_to(AT.parse::<Timestamp>()? + Duration::from_secs(minutes * 60));
            let beside = Beside {
                moves: waits(&desk)?,
                ..Beside::default()
            };
            let named = desk.piece_beside("dev-row", Ended, &beside)?;
            let roster = Roster::of(desk.store())?;
            let member = roster.by_session("local_dev-row").ok_or("no member")?;
            let listed = desk.co("dev-row").free_rows(member, &beside.moves)?.0;
            let took = desk.co("dev-row").take(desk.id(), alone("B", beside.moves));
            match expected {
                Ok(why) => {
                    let named = named.ok_or_else(|| format!("{case}: none is named"))?;
                    assert_eq!(named.free.row.id(), "B", "{case}");
                    let why = format!("(A for {why})");
                    assert!(named.to_string().contains(&why), "{case}: {named}");
                    // The list has no row that the plan means for its reader: that one is named.
                    let listed = listed.iter().any(|one| one.row.id() == "B");
                    assert_eq!(listed, owner != "dev-row", "{case}");
                    assert_eq!(took?.row.id(), "B", "{case}");
                }
                Err(says) => {
                    let named = named.map(|named| named.free.row.id().to_owned());
                    assert_ne!(named.as_deref(), Some("B"), "{case}");
                    assert_eq!(listed, Vec::new(), "{case}");
                    let refused = took.err().ok_or("taken")?.to_string();
                    assert!(refused.contains("A in work"), "{case}: {refused}");
                    assert!(refused.contains(says), "{case}: {refused}");
                }
            }
        }
    }
    Ok(())
}

/// Break: let a question that names a task alone excuse each row that its member holds there, and one of them
/// gathers all the rows of the task.
#[test]
fn a_question_for_the_whole_task_excuses_the_only_row_held_there() -> Outcome {
    let mut desk = desk()?;
    let free = "free (developer)";
    desk.plan(&[
        ("A", free, "any", "open"),
        ("B", free, "any", "open"),
        ("C", free, "any", "open"),
    ])?;
    let at: At = AT.parse()?;
    let take = |desk: &Desk, row: &str| {
        let moves = Moves {
            questions: BTreeSet::from([OpenQuestion {
                task: desk.id().clone(),
                row: None,
                at,
            }]),
            ..Moves::default()
        };
        desk.co("dev-row").take(desk.id(), alone(row, moves))
    };
    take(&desk, "A")?;
    desk = desk.later();
    take(&desk, "B")?;
    let refused = take(&desk, "C").err().ok_or("taken")?.to_string();
    assert!(refused.contains("A, "), "{refused}");
    assert!(refused.contains("names no row"), "{refused}");
    Ok(())
}

/// Break: name a member's own rows in the plan's order before the first order was written.
#[test]
fn before_the_first_order_the_own_row_on_the_soonest_orbit_comes_first() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
        ("C", "dev-row", "any", "open"),
    ])?;
    for (row, to) in [("A", Orbit::Later), ("C", Orbit::Now)] {
        let moved = RowMoved {
            row: row.to_owned(),
            to: Some(to),
            word: None,
        };
        desk.write_as("manager", moved)?;
    }
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("C"));
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("B"));
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("A"));
    Ok(())
}

/// Breaks: name a task's rows in the plan's order; go by the tasks' numbers; read an old place;
/// or let a set row wait for its task.
#[test]
fn the_next_piece_goes_by_the_board_and_then_by_the_order_in_the_task() -> Outcome {
    let desk = desk()?;
    let second = desk.staffed_beside()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
        ("C", "dev-row", "any", "open"),
    ])?;
    let plan = fs::read_to_string(desk.path("plan.md"))?;
    let till = plan.replace("| A. work", "| Till. work");
    let kept = till
        .lines()
        .filter(|line| !line.starts_with("| B") && !line.starts_with("| C"));
    fs::write(
        desk.store().root().join(&second).join("plan.md"),
        kept.map(|line| format!("{line}\n")).collect::<String>(),
    )?;
    desk.store().order_tasks(&[&second, &desk.task]);
    desk.store().order_rows(&desk.task, &["C", "A", "B"]);
    // A place that a task was given before counts for nothing.
    desk.write_to(
        &second,
        "manager",
        Moved {
            to: Orbit::Later,
            word: None,
        },
    )?;
    desk.store().put_first(&desk.task, "B");
    for row in ["B", "Till", "C", "A"] {
        assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some(row));
    }
    Ok(())
}

/// Breaks: stop at a row that waits; or let it lose its place while it does.
#[test]
fn a_row_that_waits_is_passed_over_and_keeps_its_place() -> Outcome {
    let desk = desk()?;
    let rows = |oven: &'static str| {
        [
            ("Oven", "team-lead", "any", oven),
            ("Late", "free (developer)", "any", "open"),
            ("Bread", "free (developer)", "Oven", "open"),
        ]
    };
    desk.store().order_tasks(&[&desk.task]);
    desk.store()
        .order_rows(&desk.task, &["Bread", "Late", "Oven"]);
    desk.plan(&rows("open"))?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("Late"));
    desk.plan(&rows("done"))?;
    assert_eq!(desk.piece("dev-two", Ended)?.as_deref(), Some("Bread"));
    Ok(())
}

/// Break: read past the list, and a member hears of a piece while the company tries it with another.
#[test]
fn only_a_member_the_routing_table_names_hears_of_a_piece() -> Outcome {
    let desk = desk()?.naming(ForWhom::Members(vec!["dev-two".to_owned()]));
    desk.plan(&[("F", "free (developer)", "any", "open")])?;
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    assert_eq!(desk.piece("dev-two", Ended)?.as_deref(), Some("F"));
    let off = desk.naming(ForWhom::default());
    off.plan(&[("G", "free (developer)", "any", "open")])?;
    assert_eq!(off.piece("dev-two", Ended)?, None);
    Ok(())
}

/// Break: leave the pause out of the rows that can start, and a member goes on in a task that rests.
#[test]
fn no_own_row_of_a_paused_task_is_named() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("F", "free (developer)", "any", "open"),
    ])?;
    let word = "W-0001".parse()?;
    desk.write_as("manager", Paused { word })?;
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    Ok(())
}

/// Break: ask for the stop in the hook alone, and the end of a row names a piece under it.
#[test]
fn nothing_is_named_while_the_owner_stops_all_work() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("A", "dev-row", "any", "open")])?;
    desk.staff(Change::Held {
        at: "2026-12-17T10:00:00+00:00".parse()?,
        entry: "P-1".to_owned(),
        words: "stop".to_owned(),
        except: Default::default(),
    })?;
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    Ok(())
}

/// Breaks: name a row that the hold stops; name none while any hold stands; or count a row held back as named.
#[test]
fn a_hold_names_the_rows_it_leaves_out_alone() -> Outcome {
    let desk = desk()?;
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
    ])?;
    desk.staff(Change::Held {
        at: "2026-12-17T10:00:00+00:00".parse()?,
        entry: "P-1".to_owned(),
        words: "stop all but B".to_owned(),
        except: [format!("{}/B", desk.id())].into(),
    })?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("B"));
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    desk.staff(Change::Lifted {
        at: "2026-12-17T10:20:00+00:00".parse()?,
        entry: "P-2".to_owned(),
        words: "go on".to_owned(),
        stops: None,
    })?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("A"));
    Ok(())
}

/// Breaks: name a free row to a member that has one of its own to work on; or count one that is held.
#[test]
fn a_member_with_a_row_in_work_hears_of_no_free_one() -> Outcome {
    let desk = desk()?;
    let own = |state: &str| -> Outcome {
        desk.plan(&[
            ("A", "dev-row", "any", state),
            ("B", "dev-row", "any", "held (until run 128)"),
            ("F", "free (developer)", "any", "open"),
        ])
    };
    own("open")?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("A"));
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    own("held (until run 128)")?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("F"));
    Ok(())
}

/// Breaks: count a row whose requests are all merged as work, so its owner hears of no free one; send the owner back to
/// it.
#[test]
fn a_row_that_is_merged_and_not_yet_live_is_no_work_and_no_next_piece() -> Outcome {
    const FIRST: &str = pr!(21);
    let desk = desk()?;
    desk.plan(&[
        ("A", "free (developer)", "any", "open"),
        ("F", "free (developer)", "any", "open"),
    ])?;
    desk.co("dev-row").take(desk.id(), "A")?;
    let (url, author) = (pull(FIRST), String::new());
    desk.write_as(
        "dev-row",
        PrLinked {
            url: url.into(),
            author,
        },
    )?;
    let (url, row, beside) = (pull(FIRST), "A".to_owned(), Vec::new());
    desk.write_as(
        "dev-row",
        PrRow {
            url: url.into(),
            row,
            beside,
        },
    )?;
    desk.reported(FIRST, PrState::Merged)?;
    assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("F"));
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    Ok(())
}

/// Breaks: let an open repair by another member make the merged row its owner's work again; or let the owner's own repair
/// leave it merged.
#[test]
fn a_repair_by_another_member_holds_no_owner_at_the_merged_row() -> Outcome {
    const FIRST: &str = pr!(21);
    const REPAIR: &str = pr!(22);
    for (by, merged) in [("dev-two", true), ("dev-row", false)] {
        let desk = desk()?;
        desk.plan(&[
            ("A", "free (developer)", "any", "open"),
            ("F", "free (developer)", "any", "open"),
        ])?;
        desk.co("dev-row").take(desk.id(), "A")?;
        for (who, url) in [("dev-row", FIRST), (by, REPAIR)] {
            let author = String::new();
            desk.write_as(
                who,
                PrLinked {
                    url: pull(url).into(),
                    author,
                },
            )?;
        }
        let (row, beside) = ("A".to_owned(), Vec::new());
        desk.write_as(
            "dev-row",
            PrRow {
                url: pull(FIRST).into(),
                row,
                beside,
            },
        )?;
        desk.reported(FIRST, PrState::Merged)?;
        let mended = desk.co(by).mended(desk.id(), &pull(FIRST))?;
        desk.co(by).mends(desk.id(), &pull(REPAIR), &mended)?;

        let task = desk.store().load(desk.id().as_str())?;
        assert_eq!(task.merged_rows(None).contains_key("A"), merged, "{by}");
        if merged {
            assert_eq!(desk.piece("dev-row", Ended)?.as_deref(), Some("F"));
        }
    }
    Ok(())
}

/// Breaks: count from the first offer ever, and a lead hears that nobody took the row the moment it is offered anew; begin
/// anew with each word of a member that leaves the row; or forget who stands before them in the new offer, and that one hears
/// of the row twice.
#[test]
fn an_offer_to_all_anew_begins_its_time_again() -> Outcome {
    let mut desk = desk()?;
    desk.plan(&[("F", "free (developer)", "any", "open")])?;
    let first = desk.store().now();
    let offer = |desk: &Desk, names: &[&str]| -> Outcome {
        let roster = Roster::of(desk.store())?;
        let mut co = desk.co("dev-row");
        let to = names
            .iter()
            .map(|name| roster.by_session(&format!("local_{name}")));
        let to: Vec<_> = to.collect::<Option<_>>().ok_or("no member")?;
        let free = co.free_rows(to[0], &Moves::default())?.0;
        let told = |member: &Member| OfferedRow {
            task: desk.task.clone(),
            row: free[0].row.id().to_owned(),
            member: member.session.clone(),
        };
        co.offered(&to.into_iter().map(told).collect::<Vec<_>>())?;
        Ok(())
    };
    let since = |desk: &Desk| -> Outcome<(Vec<Timestamp>, usize)> {
        let roster = Roster::of(desk.store())?;
        let untaken = desk.co("dev-row").untaken(&roster)?;
        let heard = untaken.iter().map(|one| one.heard.len()).sum();
        Ok((untaken.iter().map(|one| one.since).collect(), heard))
    };
    offer(&desk, &["dev-row", "dev-two"])?;
    assert_eq!(since(&desk)?, (vec![first], 2));
    desk.hire("dev-new", "developer", "claude")?;
    let later = first + SignedDuration::from_mins(10);
    desk.go_to(later);
    desk.co("dev-two").pass(desk.id(), &["F"], "no time")?;
    assert_eq!(since(&desk)?, (vec![first], 2), "a word is no offer");
    offer(&desk, &["dev-new", "dev-row", "dev-two"])?;
    assert_eq!(since(&desk)?, (vec![later], 3));
    Ok(())
}

/// Breaks: name the row again to the member who just gave it back; or keep it from everybody else.
#[test]
fn a_row_is_not_named_to_the_member_who_gave_it_back() -> Outcome {
    let desk = desk()?;
    desk.plan(&[("F", "free (developer)", "any", "open")])?;
    let mut co = desk.co("dev-row");
    co.take(desk.id(), "F")?;
    co.leave(
        desk.id(),
        "F",
        Leaving::back("Another row comes first.".to_owned(), None)?,
    )?;
    assert_eq!(desk.piece("dev-row", Ended)?, None);
    assert_eq!(desk.piece("dev-two", Ended)?.as_deref(), Some("F"));
    Ok(())
}
