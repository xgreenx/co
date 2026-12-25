//! How many points of work a member holds at once, and which free rows still fit.

use std::collections::BTreeSet;
use std::fs;

use co_core::{PrLinked, PrRow, PullRequestRef};
use co_fixtures::pr;
use co_fixtures::tasks::pull;
use co_review::company::Took;
use co_store::roster::Roster;

use crate::fixture::{Desk, Outcome};

/// A row of a plan: its id, its owner, its points and its state.
type Line<'a> = (&'a str, &'a str, &'a str, &'a str);

/// The owner cell of a free row.
const FREE: &str = "free (developer)";
/// The owner cell of a row that the member began.
const OWN: &str = "dev-a (took; was free (developer))";

/// A desk with a developer who may hold `allowance` points, and a plan of `rows`, each with a file of its own.
fn desk(allowance: u8, rows: &[Line<'_>]) -> Outcome<Desk> {
    let desk = Desk::open()?.allowing(allowance);
    desk.hire("dev-a", "developer", "claude")?;
    let mut plan = "| row | owner | files | points | state |\n|---|---|---|---|---|\n".to_owned();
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
        let free = self.co("dev-a").free_rows(member, &BTreeSet::new())?;
        Ok(free.0.iter().map(|free| free.row.id().to_owned()).collect())
    }
}

/// Breaks, each of which turns a case red: count the rows and not their points; let a row in that goes past the
/// allowance; keep a big row from a member with nothing in work, or give it to one at work; count a held row or one
/// that waits; take the number from the code and not from the setting.
#[test]
fn a_row_is_free_for_a_member_whose_points_leave_room_for_it() -> Outcome {
    let cases: [(&str, u8, &[Line<'_>], &[&str]); 8] = [
        (
            "a small one beside three points",
            5,
            &[("A", OWN, "3", "open"), ("B", FREE, "2", "open")],
            &["B"],
        ),
        (
            "a larger one beside them",
            5,
            &[("A", OWN, "3", "open"), ("B", FREE, "3", "open")],
            &[],
        ),
        ("a big one with nothing in work", 5, &[("B", FREE, "8", "open")], &["B"]),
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
            &["E"],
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
            &["B"],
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
        url: url.clone(),
        author: String::new(),
    };
    desk.write_as("dev-a", linked)?;
    desk.write_as(
        "dev-a",
        PrRow {
            url,
            row: "A".to_owned(),
            beside: Vec::new(),
        },
    )?;
    assert_eq!(desk.fitting()?, ["B"]);
    Ok(())
}

/// Breaks: give a row past the allowance to whoever names it, or refuse it without what is in work; refuse one that a
/// lead gave no points, which nobody is offered.
#[test]
fn a_take_past_the_allowance_says_what_is_in_work() -> Outcome {
    let full = desk(5, &[("A", OWN, "3", "open"), ("B", FREE, "3", "open")])?;
    let task = &full.task;
    let refused = full.co("dev-a").take(full.id(), "B").err().ok_or("B was given")?;
    let said = format!("row B of {task} is 3 points, and you have 3 of 5 points in work: {task} A (3).");
    assert!(refused.to_string().starts_with(&said), "{refused}");

    let bare = desk(5, &[("B", FREE, "", "open")])?;
    let Took { row, joined, .. } = bare.co("dev-a").take(bare.id(), "B")?;
    assert_eq!((row.id(), joined.len()), ("B", 0));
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
    let Took { task, row, joined } = desk.co("dev-a").take(desk.id(), "A")?;
    assert!(joined.iter().all(|row| task.row_takes.contains_key(row.id())));
    let joined: Vec<&str> = joined.iter().map(|row| row.id()).collect();
    assert_eq!((row.id(), joined), ("A", vec!["B"]));
    assert_eq!(desk.fitting()?, Vec::<String>::new(), "C stays free for somebody else");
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

/// Breaks: let a take or an offer bring a row that another member was just offered; keep it from its own; or split two
/// rows that one member heard of together and left.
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
    let [a, b] = ["dev-a", "dev-b"].map(|name| roster.by_session(&format!("local_{name}")).expect("on the staff"));
    let free = co.free_rows(a, &BTreeSet::new())?.0;
    let beside = |member| -> Outcome<String> {
        let rows = desk.co("dev-a").small_rows_with(member, &free[0])?;
        Ok(rows.iter().map(|row| row.id()).collect())
    };
    co.offered(b, &desk.task, &[&free[1].row])?;
    assert_eq!([beside(a)?, beside(b)?], ["C", "BC"]);
    co.offered(b, &desk.task, &[&free[0].row])?;
    assert_eq!(beside(a)?, "BC", "both were the other's, and it left them");
    co.offered(a, &desk.task, &[&free[0].row])?;
    let Took { joined, .. } = co.take(desk.id(), "A")?;
    let joined: Vec<&str> = joined.iter().map(|row| row.id()).collect();
    assert_eq!(joined, ["C"]);
    Ok(())
}
