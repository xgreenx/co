//! The days a plan's row says it is due on, the rows new to a member, and a row's owner written in place.

use std::collections::HashMap;

use co_core::Plan;
use jiff::civil::date;

/// The one row of a plan whose label is `label` and state `state`.
fn row(label: &str, state: &str) -> co_core::Row {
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

/// The one row of a plan whose owner cell is `owner` and files cell `files`.
fn owned(owner: &str, files: &str) -> co_core::Row {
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
