//! The days a plan's row says it is due on, the rows new to a member, and a row's owner written in place.

use std::collections::HashMap;
use std::convert::Infallible;

use co_store::{Became, Cell, Given, HandState, Label, OwnerCell, Plan, Split, Ungiven, Unstated, Untyped};
use jiff::civil::date;

/// The one row of a plan whose label is `label` and state `state`.
fn row(label: &str, state: &str) -> co_store::Row {
    let text = format!("| task | owner | state |\n|---|---|---|\n| {label} | dev-1 | {state} |\n");
    Plan::from(text.as_str()).rows().remove(0)
}

/// Break: read the first day alone; a case-sensitive `due`; no marks between the two.
#[test]
fn a_row_is_due_on_each_day_its_text_names_after_due() {
    let due = row(
        "A. One, due 2026-12-24 07:00 UTC, then **Due** 2026-12-26 and due **2027-01-05**",
        "open",
    );
    let days = [date(2026, 12, 24), date(2026, 12, 26), date(2027, 1, 5)];
    assert_eq!(due.due().into_iter().collect::<Vec<_>>(), days);
    assert!(due.undated().is_empty());
}

/// Break: match `due` inside a word, or any day of the text.
#[test]
fn a_day_with_no_due_before_it_is_no_due_day() {
    let none = row(
        "A. Merged 2026-12-24, overdue 2026-12-24, due 07:00 UTC, due by lunch",
        "open",
    );
    assert!(none.due().is_empty() && none.undated().is_empty());
}

/// Break: drop what does not parse, and a day with no year is lost without a word.
#[test]
fn a_day_with_no_year_or_in_no_calendar_is_named_as_undated() {
    let short = row("A. One, due 12-24 17:17Z, due 2026-02-30, due 2026-12-24", "open");
    assert_eq!(short.undated().into_iter().collect::<Vec<_>>(), ["12-24", "2026-02-30"]);
    assert_eq!(short.due().into_iter().collect::<Vec<_>>(), [date(2026, 12, 24)]);
}

/// Break: read a dropped row; pass over a done one.
#[test]
fn a_dropped_row_is_due_on_no_day_and_a_done_one_is() {
    let dropped = row("A. One, due 2026-12-24, due 12-25", "Dropped");
    assert!(dropped.due().is_empty() && dropped.undated().is_empty());
    assert_eq!(row("A. One, due 2026-12-24", "done").due().len(), 1);
}

/// Break: read a changed row's owner no more, and every member hears of each new row.
#[test]
fn a_new_row_is_new_to_the_member_it_names_alone() {
    let text = |rows: &str| format!("| task | owner | state |\n|---|---|---|\n{rows}");
    let before = Plan::from(text("| A. One | dev-1 | open |\n").as_str());
    let after = Plan::from(text("| A. One | dev-1 | open |\n| B. Two | dev-2 | open |\n").as_str());
    let added = &after.rows()[1..];
    assert!(after.new_to(&before, added, "dev-2"));
    assert!(!after.new_to(&before, added, "dev-1"));
    assert!(!after.new_to(&before, added, "dev-3"));
}

/// Break: split the text at `lines()`, and the `\r\n` and the missing last line end are lost.
#[test]
fn a_new_owner_leaves_every_other_character_as_written() {
    let text = "# T\r\n\n| task | owner |\r\n|---|---|\r\n| A\u{2028}b | free |\r\n| B | dev-2 |";
    let taken = HashMap::from([("| A\u{2028}b | free |".to_owned(), "dev-1".to_owned())]);
    assert_eq!(
        Plan::from(text).with_owners(&taken),
        "# T\r\n\n| task | owner |\r\n|---|---|\r\n| A\u{2028}b | dev-1 |\r\n| B | dev-2 |"
    );
}

/// Break: count the text's lines another way than the tables do, and a line separator inside an earlier cell puts the new
/// row above the table's last one.
#[test]
fn a_new_row_goes_under_the_last_one() {
    let text = "## Work\n\n| task | owner |\r\n|---|---|\r\n| A\u{2028}b | free |\r\n| B | dev-2 |\r\n\nAfter.\n";
    assert_eq!(
        Plan::from(text).with_row("## Work", &["task", "owner"], &["C", "free"]),
        "## Work\n\n| task | owner |\r\n|---|---|\r\n| A\u{2028}b | free |\r\n| B | dev-2 |\r\n| C | free |\n\nAfter.\n"
    );
}

/// Break: take the last table whatever its columns are, read `files` apart from `files it owns`, or put the cells down
/// in the order they are given.
#[test]
fn a_new_row_stands_under_its_headings_in_the_last_table_that_has_them() {
    let cells = [("points", "3"), ("owner", "free | mine"), ("files", "src/")];
    let text = "| task | owner | files it owns | with | points |\n|---|---|---|---|---|\n| A | ada | a/ | B | 1 |\n\n\
                | task | owner |\n|---|---|\n| Old | ada |\n";
    assert_eq!(
        Plan::from(text).with_new_row("New", &cells),
        text.replace("| 1 |\n", "| 1 |\n| New | free \\| mine | src/ |  | 3 |\n")
    );
    let added = "## Rows\n\n| task | points | owner | files |\n|---|---|---|---|\n| New | 3 | free \\| mine | src/ |\n";
    assert_eq!(
        Plan::from("# T\n").with_new_row("New", &cells),
        format!("# T\n\n{added}")
    );
    assert_eq!(Plan::from("").with_new_row("New", &cells), added);
}

/// Break: answer the text as it was where no such cell stands, so a caller takes the write for done.
#[test]
fn a_cell_is_written_only_where_it_stands() {
    let text = "| task | owner |\n|---|---|\n| A | ada |\n";
    let plan = Plan::from(text);
    assert_eq!(
        plan.with_cell("| A | ada |", "owner", "bo"),
        Some(text.replace("| ada |", "| bo |"))
    );
    assert_eq!(plan.with_cell("| A | ada |", "feature", "Talk"), None);
    assert_eq!(plan.with_cell("| B | ada |", "owner", "bo"), None);
}

/// The one row of a plan whose owner cell is `owner` and files cell `files`.
fn owned(owner: &str, files: &str) -> co_store::Row {
    let text = format!("| task | owner | files | state |\n|---|---|---|---|\n| A | {owner} | {files} | open |\n");
    Plan::from(text.as_str()).rows().remove(0)
}

/// Break: match a name inside a longer one, or let the first place it stands decide although a later one is whole.
#[test]
fn an_owner_cell_names_a_member_by_its_whole_name() {
    let named = |owner: &str| owned(owner, "").owned_by("dev-1");
    assert_eq!(
        [
            "dev-1",
            "dev-12, **dev-1**",
            "dev-12",
            "x-dev-1",
            "dev-1-old",
            "dév-1é",
            "dev-2 (dev-1 reviews)"
        ]
        .map(named),
        [true, true, false, false, false, false, false]
    );
}

/// Break: order the owners by the names asked, not by where the cell holds each.
#[test]
fn the_first_owner_is_the_one_the_cell_names_first() {
    let row = owned("dev-12 with dev-3, dev-1", "");
    assert_eq!(row.first_owner(["dev-1", "", "dev-3"]), Some("dev-3"));
    assert_eq!(row.first_owner(["dev-2"]), None);
}

/// Break: match the name inside a path or a longer name, or in one case alone; read the text of a link.
#[test]
fn a_files_cell_names_a_repository_whole_in_any_case() {
    let named = |files: &str| owned("dev-1", files).names_repo("acme/ai-site");
    assert_eq!(
        [
            "acme/ai-site",
            "AI-Site: `docs/`",
            "crates/ai-site/src",
            "ai-site-2",
            "other/ai-site",
            "https://github.com/acme/ai-site/pull/9",
        ]
        .map(named),
        [true, true, false, false, false, false]
    );
}

/// Break: match a branch inside a longer one.
#[test]
fn a_row_names_a_branch_whole() {
    let named = |owner: &str| owned(owner, "").names_branch("t010-core");
    assert_eq!(
        ["dev-1 on `t010-core`", "t010-core-2", "dev-10/t010-core"].map(named),
        [true, false, false]
    );
}

/// Break: read any name in the cell as a wait, though rows that run side by side name each other, a row it goes before
/// waits for it, and a note in parentheses or the one row it cannot run beside says no order.
#[test]
fn a_row_waits_for_the_rows_it_names_beside_it_and_that_do_not_name_it() {
    let rows = [
        ("Mark", "any"),
        ("Runs", "Mark"),
        ("Bell", "after Mark and Runs"),
        ("G1", "G2"),
        ("G2", "G1"),
        ("First", "before Bell"),
        ("Alone", "every row but Mark"),
        ("Free", "any (Mark waits for 501)"),
        ("Apart", "not with Mark"),
        ("Marker", "Mar"),
    ];
    let table = "| task | owner | files it owns | runs in parallel with | state |\n|---|---|---|---|---|\n".to_owned();
    let lines = rows.map(|(id, beside)| format!("| **{id}: work** | dev-1 | a.rs | {beside} | open |\n"));
    let rows = Plan::from((table + &lines.concat()).as_str()).open_rows();
    let first = rows.iter().map(|row| (row.id(), row.first_of(&rows)));
    let waiting: Vec<_> = first.filter(|(_, first)| !first.is_empty()).collect();
    assert_eq!(waiting, [("Runs", vec!["Mark"]), ("Bell", vec!["Mark", "Runs"])]);
}

/// Break: read a release's wait, a wait of the files cell or the name, a closed row's name, a row named as running
/// beside, or a row the plan held open already; stop at a link or a note between two names; take a row for another of
/// its id.
#[test]
fn a_new_or_reopened_row_waits_for_the_open_rows_it_says_it_comes_after() {
    let header = "| task | owner | files it owns | runs in parallel with | state |\n|---|---|---|---|---|\n";
    let plan = |rows: &[&str]| Plan::from((header.to_owned() + &rows.join("\n")).as_str());
    let before = plan(&[
        "| Core: the types | dev-1 | a.rs | any | open |",
        "| Held | dev-1 | b.rs | after Core | open |",
        "| Again | dev-1 | c.rs | after Core | done |",
        "| Gone | dev-1 | d.rs | any | done |",
        "| Twin: the first | dev-1 | d.rs | any | open |",
    ]);
    let after = plan(&[
        "| Core: the types | dev-1 | a.rs | any | open |",
        "| Held | dev-1 | b.rs | after Core, still | open |",
        "| Again | dev-1 | c.rs | after Core | open |",
        "| Gone | dev-1 | d.rs | any | done |",
        "| Api | dev-1 | a.rs | after Core and Again; parallel with Held | open |",
        "| State | dev-1 | e.rs | any | open (waits on **Core**) |",
        "| Owner | dev-1, after Core merges | e.rs | any | open |",
        "| Prose | dev-1 | e.rs | after a day, when Core is in use | open |",
        "| Linked | dev-1 | e.rs | after Core [7](https://github.com/acme/app/pull/7) and Held | open |",
        "| Noted | dev-1 | e.rs | after Core (merged) and Held | open |",
        "| Twin: the first | dev-1 | d.rs | any | open |",
        "| Twin: the second | dev-1 | d.rs | after Core | open |",
        "| Closed | dev-1 | e.rs | after Gone | open |",
        "| Beside | dev-1 | e.rs | parallel with Core | open |",
        "| Bare | dev-1 | e.rs | Core | open |",
        "| Turned | dev-1 | e.rs | after Gone, not Core | open |",
        "| Files | dev-1 | e.rs, after Core | any | open |",
        "| Named after Core | dev-1 | e.rs | any | open |",
        "| **R. Release 1.2** | dev-1 | e.rs | after Core | open |",
        "| Report: the numbers | dev-1 | e.rs | after Core | open |",
        "| Reporter | dev-1 | e.rs | after Core | open |",
    ]);
    let waiting = after.waiting_since(&before);
    let waiting: Vec<_> = waiting
        .iter()
        .map(|(row, first)| (row.id(), first.iter().map(String::as_str).collect::<Vec<_>>().join(" ")))
        .collect();
    assert_eq!(
        waiting,
        [
            ("Again", "Core"),
            ("Api", "Again Core"),
            ("State", "Core"),
            ("Owner", "Core"),
            ("Linked", "Core Held"),
            ("Noted", "Core Held"),
            ("Twin", "Core"),
            ("Reporter", "Core")
        ]
        .map(|(row, first)| (row, first.to_owned()))
    );
    assert!(after.waiting_since(&after).is_empty());
}

/// Break: read one name of the column alone, or a cell under `waits for` without the word.
#[test]
fn the_rows_that_come_first_stand_under_any_name_of_their_column() {
    let first = |column: &str, cell: &str| {
        let text = format!(
            "| task | owner | {column} | state |\n|---|---|---|---|\n| Core | dev-1 | | open |\n| Api | dev-1 | {cell} | \
             open |\n"
        );
        let waiting = Plan::from(text.as_str()).waiting_since(&Plan::from(""));
        waiting.into_iter().flat_map(|(_, first)| first).collect::<Vec<_>>()
    };
    for column in ["waits for", "after", "starts after"] {
        assert_eq!(first(column, "Core"), ["Core"], "{column}");
    }
    for column in ["runs in parallel with", "parallel with"] {
        assert_eq!(first(column, "after Core"), ["Core"], "{column}");
        assert!(first(column, "Core").is_empty(), "{column}");
    }
}

/// Break: end the name inside its bold words, keep the id before a stop or before bold words, or show a part of a long
/// sentence.
#[test]
fn a_label_gives_its_name_and_a_whole_sentence() {
    let parts = |label: &str| {
        let Label { name, says, .. } = label.into();
        (name, says.unwrap_or_default())
    };
    let told = |name: &str, says: &str| (name.to_owned(), says.to_owned());
    let long = format!("S6 **The shop has a sign** Its {}.", "long ".repeat(40));

    assert_eq!(
        parts("D8 **Orders are of three kinds: now, next (on Monday), later.** Each order says its kind. More."),
        told(
            "Orders are of three kinds: now, next, later",
            "Each order says its kind."
        )
    );
    assert_eq!(
        parts("**Till: `count` tells the day** `[build]` (Ada, 1 May). Its sum is whole. It is loud."),
        told("count tells the day", "Its sum is whole.")
    );
    assert_eq!(
        parts("**Till: a day's count is told at its end** `[build]`. Its sum is whole."),
        told("A day's count is told at its end", "Its sum is whole.")
    );
    assert_eq!(
        parts("Till **a day's count is told:** first by voice, then on paper"),
        told("A day's count is told", "")
    );
    assert_eq!(parts("Till: v2 counts"), told("v2 counts", ""));
    assert_eq!(parts("Till. It counts"), told("It counts", ""));
    assert_eq!(parts("**The shop: a sign**"), told("The shop: a sign", ""));
    assert_eq!(parts("**The cart** and its goods"), told("The cart", ""));
    assert_eq!(
        parts("AF2. Count v1.2 of the goods (by hand). The till waits"),
        told("Count v1.2 of the goods", "")
    );
    assert_eq!(parts("Cart the first"), told("Cart the first", ""));
    assert_eq!(parts("PR 1: the till"), told("PR 1: the till", ""));
    let listed = format!("Read all: the cart; {}", "goods, ".repeat(40));
    assert_eq!(parts(&listed), told("Read all", ""));
    assert_eq!(
        parts("Look under .goods/ (by hand): each"),
        told("Look under .goods/: each", "")
    );
    assert_eq!(parts("**F12.**"), told("F12", ""));
    assert_eq!(parts(&long), told("The shop has a sign", ""));
    assert_eq!(Label::from("D8 **A `cart`** goes").text, "D8 A cart goes");
}

/// Break: read a note as an owner, or a name with a note beside it as a wish.
#[test]
fn an_owner_cell_says_whose_the_row_is() {
    let took = |by, was| Ok(OwnerCell::Took { by, was });
    for (cell, whose) in [
        ("free (developer)", Ok(OwnerCell::Free("developer"))),
        ("dev-1", Ok(OwnerCell::Wish("dev-1"))),
        ("dev-1 (from dev-2); dev-3 reads", Ok(OwnerCell::Only(vec!["dev-1"]))),
        ("dev-1; dev-2 the test", Ok(OwnerCell::Only(vec!["dev-1"]))),
        ("only dev-1", Ok(OwnerCell::Only(vec!["dev-1"]))),
        (
            "dev-1, dev-2 and dev-3",
            Ok(OwnerCell::Only(vec!["dev-1", "dev-2", "dev-3"])),
        ),
        ("dev-1 (took; was free (developer))", took("dev-1", "free (developer)")),
        (
            "dev-1 (took; was dev-1 (from dev-2))",
            took("dev-1", "dev-1 (from dev-2)"),
        ),
    ] {
        assert_eq!(OwnerCell::try_from(cell), whose, "{cell}");
    }
    for cell in ["", "free (developer), after the gate", "whoever is there first"] {
        assert!(OwnerCell::try_from(cell).is_err(), "{cell}");
    }
    for cell in [
        "free (developer)",
        "dev-1",
        "only dev-1",
        "dev-1 (took; was only dev-1)",
    ] {
        let whose = OwnerCell::try_from(cell).expect("an owner");
        assert_eq!(whose.to_string(), cell);
    }
    let plan = |owner: &str| Plan::from(format!("| row | owner |\n|---|---|\n| A | {owner} |\n").as_str()).open_rows();
    let named = &plan("dev-1; dev-2 the test")[0];
    let taken = &plan(&named.taken_by("dev-1"))[0];
    assert_eq!(
        (taken.taker(), taken.took("dev-1")),
        (Some("dev-1"), Some("dev-1; dev-2 the test"))
    );
}

/// A plan of the rows `rows`, each `label | owner | after | state`.
fn planned(rows: &[&str]) -> Plan {
    let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
    Plan::from(format!("| task | owner | after | state |\n|---|---|---|---|\n{rows}").as_str())
}

/// What `after`, written over `before` as the plan of T-0001, says that only `co` may, by row id, with the line as it
/// should read; `T-0002` has the rows `others`.
fn typed(before: &[&str], after: &[&str], others: &[&str]) -> Vec<(String, Vec<Untyped>, Option<String>)> {
    let other = planned(others);
    let plans = |task: &str| {
        Ok::<_, Infallible>(if task == "T-0002" {
            other.clone()
        } else {
            Plan::from("")
        })
    };
    let Ok(typed) = planned(after).typed(&planned(before), "T-0001", plans);
    typed.into_iter().map(|one| (one.id, one.why, one.line)).collect()
}

/// Breaks: let a hand write end a row, or take a finished row that moves or gains a note for one that ends now.
#[test]
fn a_hand_write_ends_no_row_as_done() {
    let before = [
        "Cart | dev-1 | any | open",
        "Till | dev-1 | any | held (the paint dries)",
        "Sign | dev-1 | any | dropped",
        "Lamp | dev-1 | any | done",
        "Gate | dev-1 | any | done",
        "Gate anew | dev-1 | any | open",
    ];
    let after = [
        "Cart | dev-1 | any | done",
        "Till | dev-1 | any | done, but for the lid",
        "Sign | dev-1 | any | done",
        "Shelf | dev-1 | any | done",
        "Lamp of brass | dev-1 | any | done (it shines)",
        "Gate | dev-1 | any | done",
        "Gate anew | dev-1 | any | done",
    ];
    let done = |row: &str, line: &str| {
        let why = Untyped::Done {
            task: "T-0001".to_owned(),
            row: row.to_owned(),
        };
        (row.to_owned(), vec![why], Some(format!("| {line} |")))
    };
    assert_eq!(
        typed(&before, &after, &[]),
        [
            done("Cart", "Cart | dev-1 | any | open"),
            done("Till", "Till | dev-1 | any | held (the paint dries)"),
            done("Sign", "Sign | dev-1 | any | open"),
            done("Shelf", "Shelf | dev-1 | any | open"),
            done("Gate", "Gate anew | dev-1 | any | open"),
        ]
    );
}

/// Breaks: let a row of a new state through, or refuse `held (<why>)`, a closed row or a state as it stood; let a take
/// be written, changed or taken away by hand, or a taken row be left out; let an owner cell no offer reaches through;
/// hold a finished row's take against a new row of its word, or against its leaving; let a new row copy a finished
/// one's take, or give its word to another member by hand; compare a row with the other of its pair.
#[test]
fn a_hand_write_types_no_state_and_no_take_of_co_s() {
    let took = "dev-1 (took; was free (developer))";
    let before = [
        "Cart | dev-1 | any | open".to_owned(),
        "Till | dev-1 | any | open".to_owned(),
        "Sign | dev-1 | any | open".to_owned(),
        "Lamp | dev-1 | any | open".to_owned(),
        "Door the old | dev-1 | any | in progress".to_owned(),
        "Gate | free (developer) | any | open".to_owned(),
        format!("Shelf | {took} | any | open"),
        "Porch | dev-1 | any | open".to_owned(),
        "Roof | dev-1 | any | open".to_owned(),
        format!("Bench | {took} | any | open"),
        "Stair | dev-1 | any | open".to_owned(),
        format!("Kiln | {took} | any | done"),
        format!("Vise | {took} | any | done"),
        format!("Oven | {took} | any | done"),
        format!("Mill | {took} | any | done"),
        format!("Rail | {took} | any | open"),
        "Rail | dev-2 | any | open".to_owned(),
    ];
    let after = [
        "Cart | dev-1 | any | waiting".to_owned(),
        "Till | dev-1 | any | in review".to_owned(),
        "Sign | dev-1 | any | parked till Monday".to_owned(),
        "Lamp | dev-1 | any | held (the owner thinks it over)".to_owned(),
        "Door the new | dev-1 | any | in progress".to_owned(),
        format!("Gate | {took} | any | open"),
        "Shelf | dev-1 | any | open".to_owned(),
        "Porch | whoever comes first | any | open".to_owned(),
        "Roof | dev-1 | any | dropped".to_owned(),
        "Kiln again | free (developer) | any | open".to_owned(),
        format!("Rail | {took} | any | open"),
        "Rail | dev-2 | any | held (the paint dries)".to_owned(),
        format!("Oven | {took} | any | done"),
        format!("Oven anew | {took} | any | open"),
        "Mill anew | dev-2 (took; was free (developer)) | any | open".to_owned(),
    ];
    let [before, after] = [&before[..], &after[..]].map(|rows| rows.iter().map(String::as_str).collect::<Vec<_>>());
    let line = |text: &str| Some(format!("| {text} |"));

    assert_eq!(
        typed(&before, &after, &[]),
        [
            (
                "Cart".to_owned(),
                vec![Untyped::State("waiting".to_owned())],
                line("Cart | dev-1 | any | open")
            ),
            (
                "Till".to_owned(),
                vec![Untyped::State("in review".to_owned())],
                line("Till | dev-1 | any | open")
            ),
            (
                "Sign".to_owned(),
                vec![Untyped::State("parked till Monday".to_owned())],
                line("Sign | dev-1 | any | held (parked till Monday)")
            ),
            (
                "Gate".to_owned(),
                vec![Untyped::Took],
                line("Gate | free (developer) | any | open")
            ),
            (
                "Shelf".to_owned(),
                vec![Untyped::Took],
                line(&format!("Shelf | {took} | any | open"))
            ),
            ("Porch".to_owned(), vec![Untyped::Owner], None),
            (
                "Oven".to_owned(),
                vec![Untyped::Took],
                line("Oven anew | free (developer) | any | open")
            ),
            (
                "Mill".to_owned(),
                vec![Untyped::Took],
                line("Mill anew | free (developer) | any | open")
            ),
            (
                "Bench".to_owned(),
                vec![Untyped::Left],
                line(&format!("Bench | {took} | any | dropped"))
            ),
        ]
    );
    assert_eq!(typed(&after, &after, &[]), []);
}

/// Breaks: let a name no plan has through, or the owner with no question; refuse a row of another plan, a question, a
/// request or a day; mend one fault of a row alone.
#[test]
fn an_after_cell_names_only_what_co_can_watch() {
    let before = ["Core | dev-1 | any | open"];
    let after = [
        "Core | dev-1 | any | open",
        "Cart | dev-1 | Core, T-0002 Ink, Q-0012, 2026-12-31, https://github.com/acme/shop/pull/7 | open",
        "Till | dev-1 | Core, the paint dries | open",
        "Sign | dev-1 | owner | open",
        "Lamp | dev-1 | T-0002 Quill | open",
        "Rack | dev-1 | Core, the rain stops | waiting",
    ];
    let cell = |text: &str| Some(format!("| {text} |"));

    assert_eq!(
        typed(&before, &after, &["Ink | dev-1 | any | open"]),
        [
            (
                "Till".to_owned(),
                vec![Untyped::Unnamed("the paint dries".to_owned())],
                cell("Till | dev-1 | Core | open")
            ),
            (
                "Sign".to_owned(),
                vec![Untyped::Unasked],
                cell("Sign | dev-1 | any | open")
            ),
            (
                "Lamp".to_owned(),
                vec![Untyped::Unnamed("T-0002 Quill".to_owned())],
                cell("Lamp | dev-1 | any | open")
            ),
            (
                "Rack".to_owned(),
                vec![
                    Untyped::State("waiting".to_owned()),
                    Untyped::Unnamed("the rain stops".to_owned())
                ],
                cell("Rack | dev-1 | Core | open")
            ),
        ]
    );
}

/// Breaks: look for a circle in the row's own plan alone, or follow a done row's waits; refuse a second open row of one
/// word that the write did not touch, or one of a pair that stood before.
#[test]
fn a_circle_of_waits_and_a_second_row_of_one_word_are_refused() {
    let before = [
        "Cart | dev-1 | any | open",
        "Till | dev-1 | any | open",
        "Till | dev-2 | any | open",
        "Roof | dev-1 | Sign | done",
    ];
    let after = [
        "Cart | dev-1 | T-0002 Ink | open",
        "Till | dev-1 | any | open",
        "Till | dev-2 | any | held (the paint dries)",
        "Sign | dev-1 | Till, Roof | open",
        "Roof | dev-1 | Sign | done",
        "Lamp | dev-1 | any | open",
        "Lamp | dev-2 | any | open",
    ];
    let others = ["Ink | dev-1 | T-0001 Cart | open"];

    assert_eq!(
        typed(&before, &after, &others),
        [
            (
                "Cart".to_owned(),
                vec![Untyped::Circle(vec![
                    "Cart".to_owned(),
                    "T-0002 Ink".to_owned(),
                    "Cart".to_owned()
                ])],
                None
            ),
            ("Lamp".to_owned(), vec![Untyped::Twice], None),
            ("Lamp".to_owned(), vec![Untyped::Twice], None),
        ]
    );
}

/// Breaks: refuse a typed state in a table without `after`, or let a write take `after` out of a table; set a row's
/// table beside the first table under its heading; refuse a finished row moved to a table without `after`.
#[test]
fn a_table_without_after_keeps_its_states_and_keeps_after_once_it_has_it() {
    let old = Plan::from("## Rows\n\n| task | owner | state |\n|---|---|---|\n| Cart | dev-1 | open |\n");
    let waits =
        Plan::from("## Rows\n\n| task | owner | state |\n|---|---|---|\n| Cart | dev-1 | waiting on the paint |\n");
    let none = |_: &str| Ok::<_, Infallible>(Plan::from(""));
    let Ok(typed) = waits.typed(&old, "T-0001", none);
    assert_eq!(typed, []);

    let with =
        Plan::from("## Rows\n\n| task | owner | after | state |\n|---|---|---|---|\n| Cart | dev-1 | any | open |\n");
    let Ok(typed) = old.typed(&with, "T-0001", none);
    let told: Vec<(String, Vec<Untyped>)> = typed.into_iter().map(|one| (one.id, one.why)).collect();
    assert_eq!(told, [("Rows".to_owned(), vec![Untyped::Lost("after")])]);

    let two = |state: &str| {
        Plan::from(
            format!(
                "## Rows\n\n| task | owner | state |\n|---|---|---|\n| Cart | dev-1 | open |\n\n\
                 | task | owner | after | state |\n|---|---|---|---|\n| Bolt | dev-1 | any | {state} |\n"
            )
            .as_str(),
        )
    };
    let Ok(typed) = two("held (the rain)").typed(&two("open"), "T-0001", none);
    assert_eq!(typed, []);

    let was = Plan::from(
        "## Rows\n\n| task | owner | after | state |\n|---|---|---|---|\n| Bolt | dev-1 | any | open |\n\
         | Cart | dev-1 | any | done |\n",
    );
    let moved = Plan::from(
        "## Rows\n\n| task | owner | after | state |\n|---|---|---|---|\n| Bolt | dev-1 | any | open |\n\n\
         ## Done\n\n| task | owner | state |\n|---|---|---|\n| Cart | dev-1 | done |\n",
    );
    let Ok(typed) = moved.typed(&was, "T-0001", none);
    assert_eq!(typed, []);
}

/// Break: read a plan that does not read as one with no rows.
#[test]
fn a_plan_that_does_not_read_ends_the_check_with_its_fault() {
    let after = planned(&["Cart | dev-1 | T-0002 Ink | open"]);
    let fault = "the plan of T-0002 does not read";
    assert_eq!(after.typed(&planned(&[]), "T-0001", |_| Err(fault)), Err(fault));
}

/// Breaks: fill `after` from the `after` column alone, or leave out the rows that a row's other cells name; open a
/// `waiting` row that names nothing, or write a hold that says not for what; give a table that has `after` a second one.
#[test]
fn a_plan_without_after_gets_it_filled_from_what_its_rows_said_of_their_order() {
    let before = Plan::from(
        "# Plan\n\n## Rows\n\n| task | owner | runs in parallel with | state |\n|---|---|---|---|\n\
         | Core | dev-1 | – | open |\n| Mark | dev-2 | after Core | waiting |\n| Lamp | dev-3 | – | waiting |\n\
         | Pipe | dev-3 | – | waiting on the paint |\n| Wall | dev-3 | – | held |\n\
         | Rack | dev-1 | – | in review |\n| Sign | dev-1 | – | parked till Monday |\n\
         | Gate | dev-1 | – | held (the paint) |\n| Roof | dev-1 | Core | done |\n\nA line after.\n",
    );
    let Ok(Some((text, rows))) = before.ordered(date(2026, 12, 25), &[]) else {
        panic!("a plan without after is left as it was");
    };
    assert_eq!(
        text,
        "# Plan\n\n## Rows\n\n| task | owner | runs in parallel with | after | points | feature | state |\n|---|---|---|---|---|---|---|\n\
         | Core | dev-1 | – | any |  |  | open |\n| Mark | dev-2 | after Core | Core |  |  | open |\n\
         | Lamp | dev-3 | – | any |  |  | waiting |\n| Pipe | dev-3 | – | any |  |  | held (waiting on the paint) |\n\
         | Wall | dev-3 | – | any |  |  | held |\n| Rack | dev-1 | – | any |  |  | open |\n\
         | Sign | dev-1 | – | any |  |  | held (parked till Monday) |\n| Gate | dev-1 | – | any |  |  | held (the paint) |\n\
         | Roof | dev-1 | Core | Core |  |  | done |\n\nA line after.\n"
    );
    let now = |state: &str| Became::Now(state.to_owned());
    let changed: Vec<(&str, &Became)> = rows.iter().map(|row| (row.id.as_str(), &row.state)).collect();
    assert_eq!(
        changed,
        [
            ("Core", &Became::Kept),
            ("Mark", &now("open")),
            ("Lamp", &Became::Unsaid),
            ("Pipe", &now("held (waiting on the paint)")),
            ("Wall", &Became::Unsaid),
            ("Rack", &now("open")),
            ("Sign", &now("held (parked till Monday)")),
            ("Gate", &Became::Kept),
            ("Roof", &Became::Kept),
        ]
    );
    let ordered = Plan::from(text.as_str());
    let Ok(refused) = ordered.typed(&before, "T-0001", |_| Ok::<_, Infallible>(Plan::from("")));
    assert_eq!(refused, []);
    assert_eq!(ordered.ordered(date(2026, 12, 25), &[]), Ok(None));
}

/// A table that has `after` gets an empty `points` and `feature` behind it, whatever columns follow, and one that has
/// either gets the other alone, `points` first; a table of no owners stays as it is. Breaks: put them at the end of the
/// line, or the other way round.
#[test]
fn a_table_with_after_gets_an_empty_points_and_feature_behind_it() {
    let owners = "| word | meaning | after |\n|---|---|---|\n| Kiln | the oven | any |\n";
    let all = "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
               | Roof | dev-1 | any | 3 | cart | open |\n";
    let before = Plan::from(
        format!(
            "{owners}\n{all}\n| task | owner | after | state |\n|---|---|---|---|\n| Core | dev-1 | any | open |\n\n\
             | task | owner | after | points |\n|---|---|---|---|\n| Mark | dev-1 | Core | 5 |\n\n\
             | task | owner | after | feature | state |\n|---|---|---|---|---|\n| Lamp | dev-1 | Core | cart | open |\n"
        )
        .as_str(),
    );
    assert_eq!(
        before.ordered(date(2026, 12, 25), &[]),
        Ok(Some((
            format!(
                "{owners}\n{all}\n| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
                 | Core | dev-1 | any |  |  | open |\n\n\
                 | task | owner | after | points | feature |\n|---|---|---|---|---|\n| Mark | dev-1 | Core | 5 |  |\n\n\
                 | task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
                 | Lamp | dev-1 | Core |  | cart | open |\n"
            ),
            Vec::new()
        )))
    );
}

/// Breaks: leave out of `after` a request, a question or a day that a state or an old order names, or keep its row
/// held; take a day gone by, a row named in a state, or the link in a note on `open`.
#[test]
fn a_state_or_an_old_order_naming_what_co_watches_opens_its_row() {
    let before = Plan::from(
        "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n| Core | dev-1 | – | open |\n\
         | Bolt | dev-1 | – | waiting for https://github.com/xgreenx/co/pull/7 |\n\
         | Desk | dev-1 | – | open (due 2027-01-04) |\n| Mill | dev-1 | – | waits for Q-0016 |\n\
         | Loft | dev-1 | after https://github.com/xgreenx/co/pull/9 | waiting |\n\
         | Hall | dev-1 | – | closed 2026-12-01 |\n| Yard | dev-1 | – | waits for Core |\n\
         | Shed | dev-1 | – | open (https://github.com/xgreenx/co/pull/3, a draft) |\n",
    );
    let Ok(Some((text, rows))) = before.ordered(date(2026, 12, 25), &[]) else {
        panic!("a plan without after is left as it was");
    };
    let cells: Vec<(&str, &str, &Became)> = rows
        .iter()
        .map(|row| (row.id.as_str(), row.after.as_str(), &row.state))
        .collect();
    let open = Became::Now("open".to_owned());
    assert_eq!(
        cells,
        [
            ("Core", "any", &Became::Kept),
            ("Bolt", "https://github.com/xgreenx/co/pull/7", &open),
            ("Desk", "2027-01-04", &open),
            ("Mill", "Q-0016", &open),
            ("Loft", "https://github.com/xgreenx/co/pull/9", &open),
            ("Hall", "any", &Became::Now("held (closed 2026-12-01)".to_owned())),
            ("Yard", "Core", &open),
            ("Shed", "any", &Became::Unsaid),
        ]
    );
    assert!(
        text.contains("| Bolt | dev-1 | – | https://github.com/xgreenx/co/pull/7 |  |  | open |"),
        "{text}"
    );
}

/// A row given by hand goes to the open row of its word, not to an ended one, and a word with only an ended row
/// refuses the plan. Break: give the cells to every row of the word.
#[test]
fn a_given_row_goes_to_the_open_row_of_its_word() {
    let before = Plan::from(
        "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n| Core | dev-1 | – | open |\n\
         | Kiln | dev-1 | – | done |\n| Kiln | dev-2 | – | waiting |\n| Gone | dev-1 | – | done |\n",
    );
    let given = |row: &str| Given {
        task: "T-0001".to_owned(),
        row: row.to_owned(),
        after: Some(cell("Core")),
        state: None,
    };
    let Ok(Some((text, _))) = before.ordered(date(2026, 12, 25), &[given("Kiln")]) else {
        panic!("a plan without after is left as it was");
    };
    assert!(text.contains("| Kiln | dev-1 | – | any |  |  | done |"), "{text}");
    assert!(text.contains("| Kiln | dev-2 | – | Core |  |  | open |"), "{text}");
    assert_eq!(
        before.ordered(date(2026, 12, 25), &[given("Gone")]),
        Err(Ungiven::Unopen {
            task: "T-0001".to_owned(),
            row: "Gone".to_owned()
        })
    );
}

/// A row given by hand whose word two open rows share is for neither, and refuses the plan. Break: give the cells to
/// the first open row of the word.
#[test]
fn a_given_row_whose_word_two_open_rows_share_is_refused() {
    let before = Plan::from(
        "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n| Core | dev-1 | – | open |\n\
         | Lost | dev-1 | – | open |\n| Lost | dev-2 | – | open |\n",
    );
    let given = Given {
        task: "T-0001".to_owned(),
        row: "Lost".to_owned(),
        after: Some(cell("Core")),
        state: None,
    };
    assert_eq!(
        before.ordered(date(2026, 12, 25), &[given]),
        Err(Ungiven::Twice {
            task: "T-0001".to_owned(),
            row: "Lost".to_owned()
        })
    );
}

/// A row a hand write adds says how much work it is, in a number of the scale; one from before the column was there
/// stays without it, and none gives its number up, nor a table its column. Breaks: ask an old row for its points, or let
/// a new one go without; take a number off the scale; let a table lose `points`; read a finished row's points for those
/// of a new row of its word.
#[test]
fn a_new_row_says_how_much_work_it_is() {
    let table = |rows: &[&str]| {
        let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
        Plan::from(
            format!("## Rows\n\n| task | owner | after | points | state |\n|---|---|---|---|---|\n{rows}").as_str(),
        )
    };
    let told = |after: &Plan, before: &Plan| -> Vec<(String, Vec<String>)> {
        let Ok(typed) = after.typed(before, "T-0001", |_| Ok::<_, Infallible>(Plan::from("")));
        let texts = |why: Vec<Untyped>| why.iter().map(ToString::to_string).collect();
        typed.into_iter().map(|one| (one.id, texts(one.why))).collect()
    };
    let before = table(&[
        "Core | dev-1 | any |  | open",
        "Mark | dev-1 | any | 3 | open",
        "Lamp | dev-1 | any | 3 | open",
        "Kiln | dev-1 | any |  | done",
    ]);
    let after = table(&[
        "Core | dev-1 | Mark |  | open",
        "Mark | dev-1 | any |  | open",
        "Lamp | dev-1 | any | 34 | open",
        "Kiln | dev-1 | any |  | open",
        "Sign | dev-1 | any |  | open",
        "Roof | dev-1 | any | 4 | open",
        "Gate | dev-1 | any | 0 | open",
        "Vane | dev-1 | any |  | dropped",
    ]);
    let scale = "0, 1, 2, 3, 5, 8, 13, 21, 34";
    let missing = || vec![format!("its cell `points` says not how much work it is: {scale}.")];
    assert_eq!(
        told(&after, &before),
        [
            ("Mark".to_owned(), missing()),
            ("Kiln".to_owned(), missing()),
            ("Sign".to_owned(), missing()),
            (
                "Roof".to_owned(),
                vec![format!("its cell `points`: `4` is none of {scale}.")]
            ),
        ]
    );
    let points: Vec<Option<u8>> = after.rows().iter().map(|row| row.points.map(u8::from)).collect();
    assert_eq!(points, [None, None, Some(34), None, None, None, Some(0), None]);

    let without =
        Plan::from("## Rows\n\n| task | owner | after | state |\n|---|---|---|---|\n| Core | dev-1 | any | open |\n");
    let lost = "the table loses its column `points`.".to_owned();
    assert_eq!(told(&without, &before), [("Rows".to_owned(), vec![lost])]);
    assert_eq!(told(&without, &Plan::from("")), []);
}

/// A state that holds the row keeps its hold whatever it names, and gives `after` nothing. Break: open a row by what
/// any state names.
#[test]
fn a_state_that_holds_keeps_its_hold_whatever_it_names() {
    let before = Plan::from(
        "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n\
         | Pair | dev-1 | – | rests: too slow; https://github.com/xgreenx/co/pull/3 stays a draft |\n",
    );
    let Ok(Some((text, rows))) = before.ordered(date(2026, 12, 25), &[]) else {
        panic!("a plan without after is left as it was");
    };
    let held = "held (rests: too slow; https://github.com/xgreenx/co/pull/3 stays a draft)";
    assert_eq!(rows[0].state, Became::Now(held.to_owned()));
    assert!(
        text.contains(&format!("| Pair | dev-1 | – | any |  |  | {held} |")),
        "{text}"
    );
}

/// Break: hold a row whose state notes something on `open`, or open it.
#[test]
fn a_note_on_open_keeps_its_state_for_the_lead_to_tell() {
    let before = Plan::from(
        "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n| Core | dev-1 | – | open |\n\
         | Kiln | dev-1 | – | open (parked) |\n| Vane | dev-1 | – | open: its second half |\n",
    );
    let Ok(Some((text, rows))) = before.ordered(date(2026, 12, 25), &[]) else {
        panic!("a plan without after is left as it was");
    };
    let states: Vec<(&str, &Became)> = rows.iter().map(|row| (row.id.as_str(), &row.state)).collect();
    assert_eq!(
        states,
        [
            ("Core", &Became::Kept),
            ("Kiln", &Became::Unsaid),
            ("Vane", &Became::Unsaid)
        ]
    );
    assert!(
        text.contains("| Kiln | dev-1 | – | any |  |  | open (parked) |"),
        "{text}"
    );
    assert!(
        text.contains("| Vane | dev-1 | – | any |  |  | open: its second half |"),
        "{text}"
    );
}

/// Break: decide the state of a waiting row before the order its lead gave it.
#[test]
fn a_wait_its_lead_gives_an_order_opens_its_row() {
    let before = Plan::from(
        "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n| Core | dev-1 | – | open |\n\
         | Lamp | dev-1 | – | waiting |\n| Kiln | dev-1 | – | waiting |\n",
    );
    let given = |row: &str, after: &str| Given {
        task: "T-0001".to_owned(),
        row: row.to_owned(),
        after: Some(cell(after)),
        state: None,
    };
    let rows = [given("Lamp", "Core"), given("Kiln", "any")];
    let Ok(Some((_, rows))) = before.ordered(date(2026, 12, 25), &rows) else {
        panic!("a plan without after is left as it was");
    };
    let cells: Vec<(&str, &str, &Became)> = rows
        .iter()
        .map(|row| (row.id.as_str(), row.after.as_str(), &row.state))
        .collect();
    assert_eq!(
        cells,
        [
            ("Core", "any", &Became::Kept),
            ("Lamp", "Core", &Became::Now("open".to_owned())),
            ("Kiln", "any", &Became::Unsaid),
        ]
    );
}

/// Breaks: let a row's own cells win over what its lead gave, or write a plan that lacks a given row.
#[test]
fn a_row_given_by_hand_has_its_cells_and_a_given_row_the_plan_lacks_leaves_it_alone() {
    let before = Plan::from(
        "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n| Core | dev-1 | – | open |\n\
         | Mark | dev-1 | after Core | waiting |\n| Lamp | dev-1 | – | waiting |\n",
    );
    let given = |row: &str, after: Option<&str>, state: Option<&str>| Given {
        task: "T-0001".to_owned(),
        row: row.to_owned(),
        after: after.map(cell),
        state: state.map(stated),
    };
    let rows = [
        given("Mark", Some("any"), None),
        given("Lamp", None, Some("held (the paint dries)")),
    ];
    let Ok(Some((text, _))) = before.ordered(date(2026, 12, 25), &rows) else {
        panic!("a plan without after is left as it was");
    };
    assert!(
        text.contains("| Mark | dev-1 | after Core | any |  |  | open |"),
        "{text}"
    );
    assert!(
        text.contains("| Lamp | dev-1 | – | any |  |  | held (the paint dries) |"),
        "{text}"
    );
    assert_eq!(
        before.ordered(date(2026, 12, 25), &[given("Gone", None, Some("open"))]),
        Err(Ungiven::Unopen {
            task: "T-0001".to_owned(),
            row: "Gone".to_owned()
        })
    );
}

/// `text` as a cell given by hand.
fn cell(text: &str) -> Cell {
    Cell::try_from(text.to_owned()).expect("one line without a pipe")
}

/// `text` as a state given by hand.
fn stated(text: &str) -> HandState {
    HandState::try_from(text.to_owned()).expect("open or held")
}

/// A state given by hand is `open` or `held (<why>)`: one that ends the row, tells it taken or that `co` reads as
/// another is refused, and so is one that would split its row. Break: take any state as given.
#[test]
fn a_given_state_is_open_or_held() {
    for other in ["done", "taken by dev-9", "waiting", "in review", "", "held"] {
        assert_eq!(
            HandState::try_from(other.to_owned()),
            Err(Unstated::Other(other.to_owned()))
        );
    }
    assert_eq!(
        HandState::try_from("open | done".to_owned()),
        Err(Unstated::Split(Split("open | done".to_owned())))
    );
    for state in ["open", "held (the owner's word)"] {
        assert_eq!(String::from(stated(state)), state);
    }
}

/// A cell given by hand that would split its row is refused; an escaped pipe stays in its cell. Break: take a given
/// cell as it is.
#[test]
fn a_given_cell_that_would_split_its_row_is_refused() {
    for split in ["Core | open", "Core\nopen", "Core\r"] {
        assert_eq!(Cell::try_from(split.to_owned()), Err(Split(split.to_owned())));
    }
    assert_eq!(&*cell("Core, a \\| b"), "Core, a \\| b");
}
