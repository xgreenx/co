//! A member is busy, and hears no row offer, while it has a row it can work on now.

use std::fs;

use co_core::{
    PrLinked,
    PrRow,
    PrTagged,
    ScopePlaces,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_store::roster::Roster;

use crate::fixture::{
    Desk,
    Outcome,
};

/// The head of a plan's table.
const HEAD: &str = "| row | owner | files | after | state |\n|---|---|---|---|---|\n";

/// Whether dev-row is busy under a plan of `rows`, with a pull request open or none. Row T is one it took; dev-two and
/// the row N of nobody's stand beside it.
fn busy(rows: &str, linked: bool) -> Outcome<bool> {
    let desk = Desk::open()?;
    for key in ["dev-row", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    fs::write(
        desk.path("plan.md"),
        format!("{HEAD}{rows}| N. later | free (developer) | n.rs | any | open |\n"),
    )?;
    if linked {
        let link = PrLinked {
            url: pull(pr!(21)).into(),
            author: String::new(),
        };
        desk.write_as("dev-row", link)?;
    }
    let busy = desk.co("manager").busy(&Roster::of(desk.store())?)?;
    assert!(
        busy.keys().all(|member| member == "local_dev-row"),
        "{busy:?}"
    );
    Ok(!busy.is_empty())
}

/// Two requests for row T leave row U to work on. Break: count the requests and not the rows they name, and dev-row
/// hears of a further row beside U; or take a row off for its design, in which none of its work is.
#[test]
fn a_request_takes_off_the_row_it_names() -> Outcome {
    let desk = Desk::open()?;
    desk.hire("dev-row", "developer", "claude")?;
    let rows = "| T. the docs | dev-row | t.rs | any | open |\n| U. more | dev-row | u.rs | any | open |\n";
    fs::write(desk.path("plan.md"), format!("{HEAD}{rows}"))?;
    let busy = || -> Outcome<bool> {
        Ok(!desk
            .co("manager")
            .busy(&Roster::of(desk.store())?)?
            .is_empty())
    };
    for url in [pull(pr!(21)), pull(pr!(22))] {
        let link = PrLinked {
            url: url.clone().into(),
            author: String::new(),
        };
        desk.write_as("dev-row", link)?;
        desk.write_as(
            "dev-row",
            PrRow {
                url: url.into(),
                row: "T".into(),
                beside: Vec::new(),
            },
        )?;
    }
    assert!(busy()?, "U is left");
    let row = "U".to_owned();
    desk.write_as(
        "dev-row",
        PrRow {
            url: pull(pr!(22)).into(),
            row,
            beside: Vec::new(),
        },
    )?;
    assert!(!busy()?, "each has its request");
    let seat = PrTagged {
        url: pull(pr!(22)).into(),
        importance: "design:developer".to_owned(),
        groups: vec![vec!["developer".to_owned()]],
        holds: ScopePlaces::default(),
    };
    desk.write_as("dev-row", seat)?;
    assert!(busy()?, "U has a design alone");
    Ok(())
}

/// The owner cell of a row dev-row took.
const TOOK: &str = "dev-row (took; was free (developer))";

/// Breaks: read the take's record alone, and a row the plan gives is no work; leave the words for work that goes on out,
/// and `in progress` reads as a hold.
#[test]
fn a_row_to_work_on_now_keeps_its_member_busy() -> Outcome {
    for owner in [TOOK, "dev-row"] {
        for state in [
            "open",
            "in progress",
            "open (after the pull request https://github.com/a/b/pull/7)",
        ] {
            let row = format!("| T. the docs | {owner} | t.rs | any | {state} |\n");
            assert!(busy(&row, false)?, "{owner}: {state}");
        }
    }
    let two = format!(
        "| T. the docs | {TOOK} | t.rs | any | open |\n| U. more | dev-row | u.rs | any | open |\n"
    );
    assert!(busy(&two, true)?, "one request is open for two rows");
    Ok(())
}

/// Breaks: read only the bare word as done, count a row on hold or one that waits, or count a request in review, and
/// that member hears of no free row.
#[test]
fn a_member_with_nothing_to_work_on_is_not_busy() -> Outcome {
    let took = |after: &str, state: &str| {
        format!("| T. the docs | {TOOK} | t.rs | {after} | {state} |\n")
    };
    let first = "| A. first | dev-two (parked) | a.rs | any | parked (P-1) |\n";
    for (why, rows, linked) in [
        ("done with a note", took("any", "done: merged"), false),
        (
            "dropped with a note",
            took("any", "dropped (live already)"),
            false,
        ),
        ("on hold", took("any", "parked (P-1)"), false),
        (
            "waits for another row",
            format!("{first}{}", took("after A", "open")),
            false,
        ),
        ("in review", took("any", "open"), true),
        ("a request and no row", String::new(), true),
        (
            "shared with another",
            took("any", "open").replace(TOOK, "dev-row, dev-two"),
            false,
        ),
    ] {
        assert!(!busy(&rows, linked)?, "{why}");
    }
    Ok(())
}

/// Break: take the note behind `done` for work left, and the row after it still waits.
#[test]
fn a_row_done_with_a_note_holds_no_other() -> Outcome {
    let rows = format!(
        "| A. first | dev-two | a.rs | any | done (live) |\n| T. next | {TOOK} | t.rs | after A | open |\n"
    );
    assert!(busy(&rows, false)?);
    Ok(())
}
