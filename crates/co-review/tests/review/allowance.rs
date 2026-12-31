//! How many points of work a member holds at once, and which free rows still fit.

use std::{
    collections::BTreeMap,
    fs,
};

use co_core::{
    Body,
    PrLinked,
    PrRow,
    PullRequestRef,
    TakeSaid,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_ledger::stages::{
    Stages,
    Standing,
};
use co_review::{
    at_rest::Moves,
    company::Took,
    leave::Leaving,
    untaken::OfferedRow,
    wanted::Wanted,
};
use co_store::{
    Next,
    Stood,
    order::Subtask,
    roster::Roster,
    task::Tasks as _,
};

use crate::fixture::{
    Desk,
    Outcome,
    also,
};

/// A row of a plan: its id, its owner, its points and its state.
type Line<'a> = (&'a str, &'a str, &'a str, &'a str);
/// A row of a plan: its id, its owner, its files and its points.
type Placed<'a> = (&'a str, &'a str, &'a str, &'a str);

/// The owner cell of a free row.
const FREE: &str = "free (developer)";
/// The owner cell of a row that the member began.
const OWN: &str = "dev-a (took; was free (developer))";

/// A desk with a developer who may hold `allowance` points, and a plan of `rows`, each with a file of its own.
fn desk(allowance: u8, rows: &[Line<'_>]) -> Outcome<Desk> {
    let desk = Desk::open()?.allowing(allowance);
    desk.hire("dev-a", "developer", "claude")?;
    let mut plan =
        "| row | owner | files | points | state |\n|---|---|---|---|---|\n".to_owned();
    for (id, owner, points, state) in rows {
        plan += &format!("| {id}. bake | {owner} | {id}.rs | {points} | {state} |\n");
    }
    fs::write(desk.path("plan.md"), plan)?;
    Ok(desk)
}

impl Desk {
    /// The ids of the rows that the member can take.
    fn fitting(&self) -> Outcome<Vec<String>> {
        let roster = Roster::of(self.store())?;
        let member = roster.by_session("local_dev-a").ok_or("no member")?;
        let free = self.co("dev-a").free_rows(member, &Moves::default())?;
        Ok(free.0.iter().map(|free| free.row.id().to_owned()).collect())
    }
}

/// Breaks, each of which turns a case red: offer a row that fits the allowance to a member at work; keep a big one from a
/// member with nothing in work; or count a held row.
#[test]
fn a_row_is_free_for_a_member_with_nothing_in_work() -> Outcome {
    let cases: [(&str, u8, &[Line<'_>], &[&str]); 8] = [
        (
            "a small one beside three points",
            5,
            &[("A", OWN, "3", "open"), ("B", FREE, "2", "open")],
            &[],
        ),
        (
            "a larger one beside them",
            5,
            &[("A", OWN, "3", "open"), ("B", FREE, "3", "open")],
            &[],
        ),
        (
            "a big one with nothing in work",
            5,
            &[("B", FREE, "8", "open")],
            &["B"],
        ),
        (
            "a big one beside one point",
            5,
            &[("A", OWN, "1", "open"), ("B", FREE, "8", "open")],
            &[],
        ),
        (
            "a fifth small row",
            5,
            &[
                ("A", OWN, "1", "open"),
                ("B", OWN, "1", "open"),
                ("C", OWN, "1", "open"),
                ("D", OWN, "1", "open"),
                ("E", FREE, "1", "open"),
            ],
            &[],
        ),
        (
            "a held row takes nothing off",
            5,
            &[("A", OWN, "5", "held (the oven)"), ("B", FREE, "5", "open")],
            &["B"],
        ),
        (
            "a larger allowance",
            8,
            &[("A", OWN, "5", "open"), ("B", FREE, "3", "open")],
            &[],
        ),
        ("a row without points", 5, &[("B", FREE, "", "open")], &[]),
    ];
    for (what, allowance, rows, fits) in cases {
        assert_eq!(desk(allowance, rows)?.fitting()?, fits, "{what}");
    }
    Ok(())
}

/// Break: count a row whose request waits for its reviews.
#[test]
fn a_row_with_an_open_request_takes_nothing_off() -> Outcome {
    let desk = desk(5, &[("A", OWN, "5", "open"), ("B", FREE, "5", "open")])?;
    assert_eq!(desk.fitting()?, Vec::<String>::new());
    let url: PullRequestRef = pull(pr!(7));
    let linked = PrLinked {
        url: url.clone().into(),
        author: String::new(),
    };
    desk.write_as("dev-a", linked)?;
    desk.write_as(
        "dev-a",
        PrRow {
            url: url.into(),
            row: "A".to_owned(),
            beside: Vec::new(),
        },
    )?;
    assert_eq!(desk.fitting()?, ["B"]);
    Ok(())
}

/// The task's rows with the files that decide which are near.
fn spread(rows: &[Placed<'_>]) -> Outcome<Desk> {
    let desk = desk(5, &[])?.asking_split();
    let mut plan =
        "| row | owner | files | points | state |\n|---|---|---|---|---|\n".to_owned();
    for (id, owner, files, points) in rows {
        plan += &format!("| {id}. bake | {owner} | {files} | {points} | open |\n");
    }
    fs::write(desk.path("plan.md"), plan)?;
    Ok(desk)
}

/// A take of `rows` with what is said.
fn wanted(rows: &[&str], alone: Option<&str>, because: Option<&str>) -> Wanted {
    Wanted {
        rows: rows.iter().map(|row| (*row).to_owned()).collect(),
        said: TakeSaid {
            alone: alone.map(str::to_owned),
            because: because.map(str::to_owned),
            ..TakeSaid::default()
        },
        ..Wanted::default()
    }
}

/// Breaks, each of which turns a case red: ask at the aim or one point under it; ask of a row that nothing fits beside;
/// ask of one big row alone whether it is one area; ask nothing of several past the aim.
#[test]
fn a_take_asks_only_where_it_misses_the_aim() -> Outcome {
    // A row that calls a further reviewer joins no other by itself, so the take names it.
    const APART: &str = ".github/workflows/ci.yml";
    let own = |points| ("A", OWN, "a.rs", points);
    let cases: [(&str, &[Placed<'_>], &[&str]); 9] = [
        (
            "five",
            &[
                ("B", FREE, "b.rs", "3"),
                ("D", FREE, "b.rs", "2"),
                ("C", FREE, APART, "1"),
            ],
            &[],
        ),
        (
            "four",
            &[own("2"), ("B", FREE, "b.rs", "2"), ("C", FREE, APART, "1")],
            &[],
        ),
        (
            "three, and one more fits",
            &[("B", FREE, "b.rs", "3"), ("C", FREE, APART, "2")],
            &["alone"],
        ),
        (
            "three, and none fits",
            &[("B", FREE, "b.rs", "3"), ("C", FREE, APART, "3")],
            &[],
        ),
        (
            "three, and one of no points",
            &[("B", FREE, "b.rs", "3"), ("C", FREE, APART, "0")],
            &[],
        ),
        (
            "six from two",
            &[own("3"), ("B", FREE, "b.rs", "3")],
            &["because"],
        ),
        (
            "a big one alone",
            &[("B", FREE, "b.rs", "5"), ("C", FREE, APART, "1")],
            &["whole"],
        ),
        (
            "a bigger one alone",
            &[("B", FREE, "b.rs", "13"), ("C", FREE, APART, "1")],
            &["whole"],
        ),
        (
            "a big one beside one",
            &[own("1"), ("B", FREE, "b.rs", "8")],
            &["because", "whole"],
        ),
    ];
    for (what, rows, asked) in cases {
        let desk = spread(rows)?;
        let took = desk.co("dev-a").take(desk.id(), also("B"));
        if asked.is_empty() {
            assert_eq!(took?.row.id(), "B", "{what}");
            continue;
        }
        let said = took.err().ok_or(what)?.to_string();
        let command = said.lines().last().unwrap_or_default();
        let flags: String = asked
            .iter()
            .map(|flag| format!(" --{flag} \"<why>\""))
            .collect();
        assert_eq!(
            command,
            format!("Run: `co take {} B{flags} --mend 'the bell'`", desk.task),
            "{what}: {said}"
        );
    }
    Ok(())
}

/// Breaks: write the take before it is answered; ask again after the answer; keep no reason, or one nobody asked for;
/// leave what was said already out of the command.
#[test]
fn a_take_that_is_answered_passes_and_keeps_the_reason() -> Outcome {
    let desk = spread(&[("A", OWN, "a.rs", "3"), ("B", FREE, "b.rs", "8")])?;
    let plan = fs::read_to_string(desk.path("plan.md"))?;
    let task = &desk.task;
    let refused = desk
        .co("dev-a")
        .take(desk.id(), also("B"))
        .err()
        .ok_or("B was given")?
        .to_string();
    let sum = format!(
        "nothing is taken yet. With this you have 11 of 5 points in work: {task} A (3), {task} B (8).\n"
    );
    assert!(refused.starts_with(&sum), "{refused}");
    assert_eq!(fs::read_to_string(desk.path("plan.md"))?, plan);

    let half = desk
        .co("dev-a")
        .take(desk.id(), also(wanted(&["B"], None, Some("it's the oven"))));
    let half = half.err().ok_or("B was given")?.to_string();
    let command = format!(
        "Run: `co take {task} B --because 'it'\\''s the oven' --whole \"<why>\" --mend 'the bell'`"
    );
    assert_eq!(half.lines().last(), Some(command.as_str()));

    let empty = desk
        .co("dev-a")
        .take(desk.id(), also(wanted(&["B"], None, Some(" "))));
    assert!(
        empty
            .err()
            .ok_or("an empty reason")?
            .to_string()
            .contains("say why")
    );

    let mut answered = also(wanted(&["B"], Some("not asked"), Some("both are the oven")));
    answered.said.whole = Some("one mould".to_owned());
    desk.co("dev-a").take(desk.id(), answered)?;
    let events = desk.store().events(task)?;
    let kept = events.iter().find_map(|event| match &event.body {
        Body::Taken(taken) => Some(taken.said.clone()),
        _ => None,
    });
    let said = TakeSaid {
        because: Some("both are the oven".to_owned()),
        whole: Some("one mould".to_owned()),
        mend: Some("the bell".to_owned()),
        ..TakeSaid::default()
    };
    assert_eq!(kept, Some(said));
    Ok(())
}

/// Breaks: name the free rows in the order of the plan, or one that does not fit; leave out the command with the row in it.
#[test]
fn a_take_under_the_aim_names_the_nearest_rows_first() -> Outcome {
    let desk = spread(&[
        ("A", FREE, "crates/oven/a.rs", "1"),
        ("B", FREE, ".github/workflows/bake.yml, docs/b.md", "2"),
        ("C", FREE, ".github/workflows/ci.yml, crates/oven/c.rs", "2"),
        ("D", FREE, ".github/workflows/ci.yml, crates/oven/a.rs", "3"),
        ("E", FREE, ".github/workflows/ci.yml, crates/oven/a.rs", "5"),
    ])?;
    let refused = desk
        .co("dev-a")
        .take(desk.id(), "A")
        .err()
        .ok_or("A was given")?;
    let refused = refused.to_string();
    let named: Vec<&str> = refused
        .lines()
        .filter_map(|line| line.split_once("--with ")?.1.get(..1))
        .collect();
    assert_eq!(named, ["D", "C", "B"], "{refused}");
    assert!(
        refused.contains(&format!("`co take {} A --with D`", desk.task)),
        "{refused}"
    );

    let alone = wanted(&["A"], Some("the others wait for a tray"), None);
    let Took { row, joined, .. } = desk.co("dev-a").take(desk.id(), alone)?;
    assert_eq!((row.id(), joined.len()), ("A", 0));
    Ok(())
}

/// Breaks: name every row that fits, however many; or give back a row's id where the member typed more of its label.
#[test]
fn a_question_names_five_rows_and_keeps_the_members_words() -> Outcome {
    const APART: &str = ".github/workflows/ci.yml";
    let free = ["B", "C", "D", "E", "F", "G", "H"].map(|id| (id, FREE, APART, "1"));
    let rows = [
        &[("A", FREE, "a.rs", "1"), ("A", OWN, "b.rs", "0")],
        &free[..],
    ]
    .concat();
    let desk = spread(&rows)?;
    let plan = fs::read_to_string(desk.path("plan.md"))?;
    fs::write(
        desk.path("plan.md"),
        plan.replacen("A. bake", "A. knead", 1),
    )?;
    let asked = desk
        .co("dev-a")
        .take(desk.id(), "A knead")
        .err()
        .ok_or("A was given")?
        .to_string();
    let task = &desk.task;
    assert_eq!(
        asked
            .matches(&format!("`co take {task} 'A knead' --with "))
            .count(),
        5,
        "{asked}"
    );
    assert!(
        asked.contains("\n- 2 more: `co take` lists them"),
        "{asked}"
    );
    assert!(
        asked.ends_with(&format!(
            "Run: `co take {task} 'A knead' --alone \"<why>\"`"
        )),
        "{asked}"
    );
    Ok(())
}

/// Breaks: join small rows although the member said why it takes this one alone; or drop the reason.
#[test]
fn a_row_taken_alone_brings_no_other() -> Outcome {
    let desk = spread(&[("A", FREE, "a.rs", "1"), ("B", FREE, "a.rs", "1")])?;
    let Took {
        task, row, joined, ..
    } = desk
        .co("dev-a")
        .take(desk.id(), wanted(&["A"], Some("B waits"), None))?;
    assert_eq!((row.id(), joined.len()), ("A", 0));
    let kept = task.events.iter().any(|event| match &event.body {
        Body::Taken(taken) => taken.said.alone.as_deref() == Some("B waits"),
        _ => false,
    });
    assert!(kept);
    Ok(())
}

/// Break: ask only of the rows the member names, and a big one joins them without a word.
#[test]
fn a_big_row_that_joins_is_asked_about_too() -> Outcome {
    let desk = spread(&[("A", FREE, "a.rs", "0"), ("B", FREE, "a.rs", "5")])?;
    let asked = desk
        .co("dev-a")
        .take(desk.id(), "A")
        .err()
        .ok_or("B joined")?
        .to_string();
    assert!(asked.contains("a part of B (5) now?"), "{asked}");
    Ok(())
}

/// Break: offer a row beside another by an id that two rows share, and the command that takes both is refused.
#[test]
fn a_row_whose_id_another_shares_goes_beside_none() -> Outcome {
    let desk = spread(&[
        ("A", FREE, "a.rs", "1"),
        ("B", FREE, "a.rs", "1"),
        ("B", "dev-b (took; was free (developer))", "b.rs", "1"),
        ("C", FREE, "c.rs", "1"),
    ])?;
    let roster = Roster::of(desk.store())?;
    let co = desk.co("dev-a");
    let member = roster.by_session("local_dev-a").ok_or("no member")?;
    let first = co.free_rows(member, &Moves::default())?.0.remove(0);
    let beside = co.members_now(&roster)?.small.with(member, &first, &[])?;
    let beside: Vec<&str> = beside.iter().map(|row| row.id()).collect();
    assert_eq!((first.row.id(), beside), ("A", vec!["C"]));
    Ok(())
}

/// Breaks: refuse the whole set for a row that is gone; keep still about it; or give nothing back when all are gone.
#[test]
fn a_set_with_a_row_gone_gives_the_rest() -> Outcome {
    let taken = "dev-b (took; was free (developer))";
    let desk = spread(&[
        ("A", taken, "a.rs", "2"),
        ("B", FREE, "b.rs", "2"),
        ("D", FREE, "d.rs", "3"),
        ("C", FREE, ".github/workflows/ci.yml, c.rs", "2"),
    ])?;
    let Took {
        row, joined, gone, ..
    } = desk
        .co("dev-a")
        .take(desk.id(), wanted(&["A", "B", "C"], None, None))?;
    let joined: Vec<&str> = joined.iter().map(|row| row.id()).collect();
    assert_eq!((row.id(), joined), ("B", vec!["C"]));
    let [gone] = &gone[..] else {
        return Err("one row was gone".into());
    };
    assert!(gone.reason().starts_with("row A of"), "{gone}");

    let asked = desk
        .co("dev-a")
        .take(desk.id(), also(wanted(&["A", "D"], None, None)));
    let asked = asked.err().ok_or("D was given")?.to_string();
    assert!(asked.contains("\nLeft out: row A of"), "{asked}");
    assert!(
        asked.ends_with(&format!(
            "`co take {} D --because \"<why>\" --mend 'the bell'`",
            desk.task
        )),
        "{asked}"
    );

    let again = desk
        .co("dev-a")
        .take(desk.id(), also(wanted(&["A", "Z"], None, None)));
    assert!(
        again
            .err()
            .ok_or("no row Z")?
            .to_string()
            .contains("0 rows named 'Z'")
    );
    Ok(())
}

/// Break: ask why a big row stays whole although a take of it said so before.
#[test]
fn a_big_row_that_was_given_up_is_not_asked_about_again() -> Outcome {
    let desk = spread(&[("B", FREE, "b.rs", "5")])?;
    desk.hire("dev-b", "developer", "claude")?;
    let mut answered = wanted(&["B"], None, None);
    answered.said.whole = Some("one mould".to_owned());
    let free = fs::read_to_string(desk.path("plan.md"))?;
    desk.co("dev-a").take(desk.id(), answered)?;
    fs::write(desk.path("plan.md"), free)?;
    let Took { row, .. } = desk.co("dev-b").take(desk.id(), "B")?;
    assert_eq!(row.id(), "B");
    Ok(())
}

/// Break: refuse a row that a lead gave no points, which nobody is offered.
#[test]
fn a_row_without_points_is_given_to_whoever_names_it() -> Outcome {
    let bare = desk(5, &[("B", FREE, "", "open")])?;
    let Took { row, joined, .. } = bare.co("dev-a").take(bare.id(), "B")?;
    assert_eq!((row.id(), joined.len()), ("B", 0));
    Ok(())
}

/// Break: stop at the rows that fit in turn, where another set comes to the aim.
#[test]
fn a_take_looks_for_the_set_that_comes_to_the_aim() -> Outcome {
    let desk = desk(
        5,
        &[
            ("A", FREE, "1", "open"),
            ("B", FREE, "1", "open"),
            ("C", FREE, "1", "open"),
            ("D", FREE, "3", "open"),
        ],
    )?;
    let Took { joined, .. } = desk.co("dev-a").take(desk.id(), "A")?;
    let joined: Vec<&str> = joined.iter().map(|row| row.id()).collect();
    assert_eq!(joined, ["B", "D"]);
    Ok(())
}

/// Break: join rows past the allowance, stop at the first one that does not fit, or log the named row's take alone.
#[test]
fn one_take_gives_the_small_rows_that_fit_and_leaves_the_rest_free() -> Outcome {
    let desk = desk(
        5,
        &[
            ("A", FREE, "2", "open"),
            ("B", FREE, "2", "open"),
            ("C", FREE, "3", "open"),
        ],
    )?;
    let Took {
        task, row, joined, ..
    } = desk.co("dev-a").take(desk.id(), "A")?;
    assert!(
        joined
            .iter()
            .all(|row| task.row_takes.contains_key(row.id()))
    );
    let joined: Vec<&str> = joined.iter().map(|row| row.id()).collect();
    assert_eq!((row.id(), joined), ("A", vec!["B"]));
    assert_eq!(
        desk.fitting()?,
        Vec::<String>::new(),
        "C stays free for somebody else"
    );
    Ok(())
}

/// Break: let a small free row join whoever gave it back a moment ago, and it is theirs again though another member was to have it.
#[test]
fn a_row_that_was_given_back_joins_no_take_of_who_gave_it() -> Outcome {
    let rows = [
        ("A", FREE, "2", "open"),
        ("B", FREE, "2", "open"),
        ("C", FREE, "1", "open"),
    ];
    let desk = desk(5, &rows)?;
    let mut co = desk.co("dev-a");
    let alone = Wanted {
        said: TakeSaid {
            alone: Some("the test's".to_owned()),
            ..TakeSaid::default()
        },
        ..Wanted::from("B")
    };
    co.take(desk.id(), alone)?;
    let back = Leaving::back("another goes on".to_owned(), None)?;
    co.leave(desk.id(), "B", back)?;
    let Took { joined, .. } = co.take(desk.id(), "A")?;
    let joined: Vec<&str> = joined.iter().map(|row| row.id()).collect();
    assert_eq!(joined, ["C"]);
    Ok(())
}

/// Break: count the taken row, which names its taker, as in work already, and nothing joins it.
#[test]
fn a_row_that_names_its_taker_brings_the_small_ones_too() -> Outcome {
    let rows = [
        ("A", "dev-a", "2", "open"),
        ("B", FREE, "2", "open"),
        ("C", FREE, "1", "open"),
    ];
    let desk = desk(5, &rows)?;
    let Took { joined, .. } = desk.co("dev-a").take(desk.id(), "A")?;
    let joined: Vec<&str> = joined.iter().map(|row| row.id()).collect();
    assert_eq!(joined, ["B", "C"]);
    Ok(())
}

/// Breaks: let a take or an offer bring a row that only another member was just offered; keep it from its own; or split two
/// rows that one member heard of together.
#[test]
fn a_row_on_offer_to_one_member_joins_no_row_of_another() -> Outcome {
    let rows = [
        ("A", FREE, "2", "open"),
        ("B", FREE, "2", "open"),
        ("C", FREE, "1", "open"),
    ];
    let desk = desk(5, &rows)?;
    desk.hire("dev-b", "developer", "claude")?;
    let roster = Roster::of(desk.store())?;
    let mut co = desk.co("dev-a");
    let [a, b] = ["dev-a", "dev-b"].map(|name| {
        roster
            .by_session(&format!("local_{name}"))
            .expect("on the staff")
    });
    let free = co.free_rows(a, &Moves::default())?.0;
    let beside = |member| -> Outcome<String> {
        let rows =
            desk.co("dev-a")
                .members_now(&roster)?
                .small
                .with(member, &free[0], &[])?;
        Ok(rows.iter().map(|row| row.id()).collect())
    };
    let told = |at: usize| OfferedRow {
        task: desk.task.clone(),
        row: free[at].row.id().to_owned(),
        member: b.session.clone(),
    };
    let unwritten =
        desk.co("dev-a")
            .members_now(&roster)?
            .small
            .with(a, &free[0], &[told(1)])?;
    let unwritten: Vec<&str> = unwritten.iter().map(|row| row.id()).collect();
    assert_eq!(
        unwritten,
        ["C"],
        "an offer that is not written yet counts as one that is"
    );
    co.offered(&[told(1)])?;
    assert_eq!([beside(a)?, beside(b)?], ["C", "BC"]);
    co.offered(&[told(0)])?;
    assert_eq!(beside(a)?, "BC", "the other heard of both together");
    let Took { joined, .. } = co.take(desk.id(), "A")?;
    let joined: Vec<&str> = joined.iter().map(|row| row.id()).collect();
    assert_eq!(joined, ["B", "C"]);
    Ok(())
}

impl Desk {
    /// How far the daemon tells the member's row `A` to be.
    pub(crate) fn told(&self, writes: bool) -> Outcome<Stages> {
        let next = if writes {
            Next::Answer
        } else {
            Next::Approve(Vec::new())
        };
        let stood = Stood {
            next,
            merged: 0,
            requests: 1,
            moved: None,
            waits: false,
        };
        let subtask = Subtask {
            task: self.id().clone(),
            row: "A".to_owned(),
        };
        Ok(Stages {
            rows: BTreeMap::from([(subtask, Standing::of(&stood, &[], None, None))]),
            failed: None,
            before: BTreeMap::new(),
            at: Some("2026-12-26T00:00:00+00:00".parse()?),
        })
    }
}

/// A member with a piece in work takes no other, whatever its points. Breaks: ask the allowance alone; go by the log where
/// the daemon tells more; pass over a mend; or count a row that is only meant for the member against another of its own.
#[test]
fn a_member_at_work_takes_nothing_but_a_mend() -> Outcome {
    let rows = [
        ("A", OWN, "1", "open"),
        ("B", FREE, "2", "open"),
        ("C", "only dev-a", "2", "open"),
    ];
    let take = |desk: &Desk, row: &str, mend: Option<&str>| {
        let wanted = Wanted {
            rows: vec![row.to_owned()],
            said: TakeSaid {
                alone: Some("the test's".to_owned()),
                mend: mend.map(str::to_owned),
                ..TakeSaid::default()
            },
            ..Wanted::default()
        };
        desk.co("dev-a")
            .take(desk.id(), wanted)
            .map(|took| took.row.id().to_owned())
    };
    let at_work = desk(8, &rows)?;
    for row in ["B", "C"] {
        let refused = take(&at_work, row, None).expect_err(row).to_string();
        assert!(refused.contains("A in work: hand it in first"), "{refused}");
    }
    assert_eq!(take(&at_work, "B", Some("the oven is cold"))?, "B");

    let waits = desk(8, &rows)?;
    *waits.stages.0.borrow_mut() = Some(waits.told(false)?);
    // `C`, which is meant for it, goes before a free one.
    assert!(take(&waits, "B", None).is_err());
    assert_eq!(take(&waits, "C", None)?, "C");

    let sent_back = desk(8, &rows[..2])?;
    *sent_back.stages.0.borrow_mut() = Some(sent_back.told(false)?);
    assert_eq!(sent_back.fitting()?, ["B"]);
    *sent_back.stages.0.borrow_mut() = Some(sent_back.told(true)?);
    assert_eq!(sent_back.fitting()?, Vec::<String>::new());
    assert!(take(&sent_back, "B", None).is_err());
    Ok(())
}
