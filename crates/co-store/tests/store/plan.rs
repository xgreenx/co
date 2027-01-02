//! The days a plan's row says it is due on, the rows new to a member, and a row's owner written in place.

use std::{
    collections::HashMap,
    convert::Infallible,
    fs,
    sync::{
        Arc,
        Barrier,
    },
    thread,
};

use co_core::Repo;
use co_fixtures::tasks::{
    TaskFolder,
    repositories,
};
use co_store::{
    Label,
    Outside,
    OwnerCell,
    Plain,
    Plan,
    Row,
    StateCell,
    Untyped,
    store::ReadStore,
    task::{
        TaskFile,
        Tasks as _,
    },
};

/// The one row of a plan whose label is `label` and state `state`.
fn row(label: &str, state: &str) -> Row {
    let text = format!(
        "| task | owner | state |\n|---|---|---|\n| {label} | dev-1 | {state} |\n"
    );
    Plan::from(text.as_str()).rows().remove(0)
}

/// Breaks: end a sentence inside parentheses, code or a word, before a small letter, or at the number of a list; keep the
/// row's id, its tags or its marks.
#[test]
fn a_row_s_text_falls_into_its_sentences() {
    let sentences = |label| row(label, "open").sentences();
    assert_eq!(
        sentences(
            "Menu. **The page opens** `[build]` (item 4. The list). It shows `a. B` at v0.2. Is it quick? yes! 1. One. 2. Two"
        ),
        [
            "The page opens (item 4. The list).",
            "It shows a. B at v0.2.",
            "Is it quick? yes!",
            "1. One.",
            "2. Two"
        ]
    );
    assert_eq!(sentences("A. one"), ["one"]);
}

/// Breaks: hold a row with a note behind its end open; end one by a word that only begins like an end, or by a sentence; or
/// call a dropped row done.
#[test]
fn a_row_is_over_with_or_without_a_note_behind_its_end() {
    for (state, over, done) in [
        ("open", false, false),
        ("in review, done soon", false, false),
        ("donee", false, false),
        ("done", true, true),
        ("Done", false, false),
        ("done, but for the lid", false, false),
        ("done (https://github.com/acme/shop/pull/9)", true, true),
        ("dropped", true, false),
        ("dropped (by P-1)", true, false),
    ] {
        let row = row("A. one", state);
        let read = (row.ended(), row.open(), row.done(), row.dropped());
        assert_eq!(read, (over, !over, done, over && !done), "{state}");
    }
}

/// Breaks: read a cell of another form for one of these; or print one otherwise than it reads.
#[test]
fn a_state_cell_reads_as_it_is_printed() {
    for (cell, state) in [
        ("open", StateCell::Open),
        ("held (until run 128)", StateCell::Held("until run 128")),
        ("done", StateCell::Done(None)),
        ("done (live)", StateCell::Done(Some("live"))),
        ("dropped", StateCell::Dropped(None)),
    ] {
        assert_eq!(StateCell::try_from(cell), Ok(state), "{cell}");
        assert_eq!(state.to_string(), cell);
    }
    assert_eq!(StateCell::try_from(""), Ok(StateCell::Open));
    for cell in [
        "in work",
        "waiting",
        "in review",
        "held",
        "held ()",
        "open (a yes)",
        "done (live",
        "Open",
    ] {
        let unknown = StateCell::try_from(cell).expect_err("no known form");
        let told = unknown.to_string();
        assert!(
            told.contains(&format!("`{cell}` is none of `open`")),
            "{told}"
        );
        assert_eq!(row("A. one", cell).on_hold(), Some(cell));
    }
}

/// Break: read a changed row's owner no more, and every member hears of each new row.
#[test]
fn a_new_row_is_new_to_the_member_it_names_alone() {
    let text = |rows: &str| format!("| task | owner | state |\n|---|---|---|\n{rows}");
    let before = Plan::from(text("| A. One | dev-1 | open |\n").as_str());
    let after = Plan::from(
        text("| A. One | dev-1 | open |\n| B. Two | dev-2 | open |\n").as_str(),
    );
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
        Plan::from(text).with_new_row("New", &cells, &[]),
        text.replace("| 1 |\n", "| 1 |\n| New | free \\| mine | src/ |  | 3 |\n")
    );
    let added = "## Rows\n\n| task | points | owner | files |\n|---|---|---|---|\n| New | 3 | free \\| mine | src/ |\n";
    assert_eq!(
        Plan::from("# T\n").with_new_row("New", &cells, &[]),
        format!("# T\n\n{added}")
    );
    assert_eq!(Plan::from("").with_new_row("New", &cells, &[]), added);

    let more = [("why", "It is slow."), ("what", "It is fast.")];
    assert_eq!(
        Plan::from(text).with_new_row("New", &cells, &more),
        Plan::from(text).with_new_row("New", &cells, &[]),
        "a table without columns for them"
    );
    let plain = text.replace("| with |", "| what |");
    assert_eq!(
        Plan::from(plain.as_str()).with_new_row("New", &cells, &more),
        plain.replace(
            "| 1 |\n",
            "| 1 |\n| New | free \\| mine | src/ | It is fast. | 3 |\n"
        )
    );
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
fn owned(owner: &str, files: &str) -> Row {
    let text = format!(
        "| task | owner | files | state |\n|---|---|---|---|\n| A | {owner} | {files} | open |\n"
    );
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

/// Breaks: match the name inside a path or a longer name, or in one case alone; read the text of a link; or leave out the
/// repository of the request that a review row reads.
#[test]
fn a_files_cell_names_a_repository_whole_in_any_case() {
    let named = |files: &str| {
        owned("dev-1", files).names_repo(&repositories(&["acme/ai-site"])[0])
    };
    assert_eq!(
        [
            "acme/ai-site",
            "AI-Site: `docs/`",
            "crates/ai-site/src",
            "ai-site-2",
            "other/ai-site",
            "https://github.com/acme/ai-site/pull/9",
            "review https://github.com/acme/ai-site/pull/9",
            "review https://github.com/other/ai-site/pull/9",
        ]
        .map(named),
        [true, true, false, false, false, false, true, false]
    );
}

/// Breaks: give each path to the first repository; take a file before a colon for a repository; or name one for a path
/// whose cell leaves it open.
#[test]
fn each_path_stands_in_the_repository_named_before_it() {
    let two = repositories(&["acme/ai-site", "acme/bakery"]);
    let paths = |repos: &[Repo], files: &str| {
        let paths = owned("dev-1", files).paths_in(repos);
        let paths = paths
            .into_iter()
            .map(|(repo, path)| format!("{} {path}", repo.unwrap_or_default()));
        paths.collect::<Vec<_>>().join(", ")
    };
    let cell = "`a.rs`; AI-Site: `b.rs`, `docs/c.md`: its head; acme/bakery: `d.rs`; other/shop: `src/**`";
    assert_eq!(
        paths(&two, cell),
        " a.rs, ai-site b.rs, ai-site docs/c.md, bakery d.rs, shop src/**"
    );
    assert_eq!(
        paths(&two, "AI-Site: `docs/`, `src/deep/`"),
        "ai-site docs, ai-site src/deep",
        "folders"
    );
    assert_eq!(
        paths(&two[..1], "`a.rs`; bakery: `b.rs`"),
        "ai-site a.rs, ai-site b.rs"
    );
    assert_eq!(
        paths(
            &two[..1],
            "`.env`, `.gitmodules`, `app/.env`, `.env.test`, `a.spec.ts`"
        ),
        "ai-site .env, ai-site .gitmodules, ai-site app/.env, ai-site .env.test, ai-site a.spec.ts",
        "files that begin with a dot"
    );
    assert_eq!(
        paths(&two[..1], "`*.md`, `a*.spec.ts`, `src/*.rs`"),
        "ai-site *.md, ai-site a*.spec.ts, ai-site src/*.rs",
        "patterns"
    );
}

/// Break: ask for a source file alone, and a row of whole folders is of no language.
#[test]
fn a_files_cell_tells_whether_it_is_of_rust() {
    for (files, is_rust) in [
        (
            "xgreenx/co: crates/co-cli/src/cmd/hook/**, their tests",
            true,
        ),
        ("`src/main.rs`", true),
        ("rust/Cargo.toml", true),
        ("xgreenx/co-ui: src/crates.ts, tests/*.spec.ts", false),
        ("xgreenx/co: the places found", false),
    ] {
        assert_eq!(owned("dev-1", files).holds_rust(), is_rust, "{files}");
    }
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

/// Breaks: keep the first row of an id alone, or the marks at an id's edges.
#[test]
fn a_plan_gives_every_row_of_an_id_in_its_order() {
    let plan = planned(&[
        "**Core.** first | dev-1 | | open",
        "Core2 | dev-1 | | open",
        "Core second | dev-2 | | open",
    ]);
    let labels =
        |id| -> Vec<&str> { plan.of_id(id).map(|row| row.label.as_str()).collect() };
    assert_eq!(labels("Core"), ["**Core.** first", "Core second"]);
    assert!(labels("core").is_empty());
}

/// Breaks: read an order from the column on the rows beside, from the owner or the state cell, or from the row's own
/// words; or read a column under another name.
#[test]
fn a_row_waits_for_what_its_after_cell_names_alone() {
    let first = |column: &str, row: &str| {
        let text = format!(
            "| task | owner | {column} | after | state |\n|---|---|---|---|---|\n| Core | dev-1 | | | open |\n{row}\n"
        );
        let plan = Plan::from(text.as_str());
        let rows = plan.rows();
        let waits = rows[1].waits_for(&rows[0]);
        let needed = rows[1].needed(Some(&plan), |_| None, &Outside::default());
        assert_eq!(needed.len(), usize::from(waits), "{row}");
        waits
    };
    assert!(first("files", "| Api | dev-1 | a.rs | Core | open |"));
    for column in [
        "runs in parallel with",
        "parallel with",
        "waits for",
        "starts after",
    ] {
        for cell in ["Core", "after Core", "waits on **Core**"] {
            assert!(
                !first(column, &format!("| Api | dev-1 | {cell} | any | open |")),
                "{column}: {cell}"
            );
        }
    }
    for row in [
        "| Api after Core | dev-1 | any | any | open |",
        "| Api | dev-1, after Core merges | any | any | open |",
        "| Api | dev-1 | any | any | open (waits on Core) |",
    ] {
        assert!(!first("runs in parallel with", row), "{row}");
    }
}

/// Break: leave one of the four cells out of the comparison; or name a row for its words, its state or the marks around a
/// name, one that closed, or a row for another of its id.
#[test]
fn a_row_is_split_anew_when_it_opens_or_its_owner_files_after_or_points_change() {
    let header =
        "| task | owner | files | after | points | state |\n|---|---|---|---|---|---|\n";
    let plan =
        |rows: &[&str]| Plan::from((header.to_owned() + &rows.join("\n")).as_str());
    let before = plan(&[
        "| Core: the types | dev-1 | `a.rs` | any | 2 | open |",
        "| Held | dev-1 | `a.rs` | Core | 2 | open |",
        "| Ends | dev-1 | `a.rs` | any | 2 | open |",
        "| Again | dev-1 | `a.rs` | any | 2 | done |",
        "| Owner | dev-1 | `a.rs` | any | 2 | open |",
        "| Files | dev-1 | `a.rs` | any | 2 | open |",
        "| After | dev-1 | `a.rs` | any | 2 | open |",
        "| Points | dev-1 | `a.rs` | any | 2 | open |",
        "| Twin: the first | dev-1 | `a.rs` | any | 2 | open |",
    ]);
    let after = plan(&[
        "| Core: the types and their names | dev-1 | `a.rs` | any | 2 | held (P-0001) |",
        "| Held | dev-1 | `a.rs` | `Core` | 2 | open |",
        "| Ends | dev-1 | `b.rs` | any | 3 | dropped |",
        "| Again | dev-1 | `a.rs` | any | 2 | open |",
        "| Owner | dev-2 | `a.rs` | any | 2 | open |",
        "| Files | dev-1 | `b.rs` | any | 2 | open |",
        "| After | dev-1 | `a.rs` | Core | 2 | open |",
        "| Points | dev-1 | `a.rs` | any | 3 | open |",
        "| Twin: the first | dev-1 | `a.rs` | any | 2 | open |",
        "| Twin: the second | dev-1 | `a.rs` | any | 2 | open |",
        "| New | dev-1 | `a.rs` | any | 2 | open |",
    ]);
    let anew = after.split_since(&before);
    let anew: Vec<&str> = anew.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(
        anew,
        [
            "Again",
            "Owner",
            "Files",
            "After",
            "Points",
            "Twin: the second",
            "New"
        ]
    );
    assert!(after.split_since(&after).is_empty());
}

/// Break: read a release's wait, a closed row's name, or a row the plan held open already; or take a row for another of
/// its id.
#[test]
fn a_new_or_reopened_row_waits_for_the_open_rows_its_after_cell_names() {
    let header = "| task | owner | after | state |\n|---|---|---|---|\n";
    let plan =
        |rows: &[&str]| Plan::from((header.to_owned() + &rows.join("\n")).as_str());
    let before = plan(&[
        "| Core: the types | dev-1 | any | open |",
        "| Held | dev-1 | Core | open |",
        "| Again | dev-1 | Core | done |",
        "| Gone | dev-1 | any | done |",
        "| Twin: the first | dev-1 | any | open |",
    ]);
    let after = plan(&[
        "| Core: the types | dev-1 | any | open |",
        "| Held | dev-1 | `Core` | open |",
        "| Again | dev-1 | Core | open |",
        "| Gone | dev-1 | any | done |",
        "| Api | dev-1 | Core, Again | open |",
        "| Twin: the first | dev-1 | any | open |",
        "| Twin: the second | dev-1 | Core | open |",
        "| Closed | dev-1 | Gone | open |",
        "| Theirs | dev-1 | T-0002 Core | open |",
        "| **R. Release 1.2** `[no build]` | dev-1 | Core | open |",
        "| Report page | dev-1 | Core | open |",
        "| Reporter | dev-1 | Core | open |",
    ]);
    let waiting = after.waiting_since(&before);
    let waiting: Vec<_> = waiting
        .iter()
        .map(|(row, first)| {
            (
                row.id(),
                first
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .collect();
    assert_eq!(
        waiting,
        [
            ("Again", "Core"),
            ("Api", "Again Core"),
            ("Twin", "Core"),
            ("Report", "Core"),
            ("Reporter", "Core")
        ]
        .map(|(row, first)| (row, first.to_owned()))
    );
    assert!(after.waiting_since(&after).is_empty());
}

/// Break: name a closed row, or one whose table has the column.
#[test]
fn the_open_rows_of_a_table_without_after_are_named() {
    let plan = Plan::from(
        "| task | owner | state |\n|---|---|---|\n| Core | dev-1 | open |\n| Mark | dev-1 | done |\n\n\
         | task | owner | after | state |\n|---|---|---|---|\n| Api | dev-1 | any | open |\n",
    );
    let rows = plan.unordered();
    assert_eq!(rows.iter().map(Row::id).collect::<Vec<_>>(), ["Core"]);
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
        parts(
            "D8 **Orders are of three kinds: now, next (on Monday), later.** Each order says its kind. More."
        ),
        told(
            "Orders are of three kinds: now, next, later",
            "Each order says its kind."
        )
    );
    assert_eq!(
        parts(
            "**Till: `count` tells the day** `[build]` (Ada, 1 May). Its sum is whole. It is loud."
        ),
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
        (
            "dev-1 (from dev-2); dev-3 reads",
            Ok(OwnerCell::Only(vec!["dev-1"])),
        ),
        ("dev-1; dev-2 the test", Ok(OwnerCell::Only(vec!["dev-1"]))),
        ("only dev-1", Ok(OwnerCell::Only(vec!["dev-1"]))),
        (
            "dev-1, dev-2 and dev-3",
            Ok(OwnerCell::Only(vec!["dev-1", "dev-2", "dev-3"])),
        ),
        (
            "dev-1 (took; was free (developer))",
            took("dev-1", "free (developer)"),
        ),
        (
            "dev-1 (took; was dev-1 (from dev-2))",
            took("dev-1", "dev-1 (from dev-2)"),
        ),
    ] {
        assert_eq!(OwnerCell::try_from(cell), whose, "{cell}");
    }
    for cell in [
        "",
        "free (developer), after the gate",
        "whoever is there first",
    ] {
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
    let plan = |owner: &str| {
        Plan::from(format!("| row | owner |\n|---|---|\n| A | {owner} |\n").as_str())
            .open_rows()
    };
    let named = &plan("dev-1; dev-2 the test")[0];
    let taken = &plan(&named.taken_by("dev-1"))[0];
    assert_eq!(
        (taken.taker(), taken.took("dev-1")),
        (Some("dev-1"), Some("dev-1; dev-2 the test"))
    );
}

/// A plan of the rows `rows`, each `label | owner | after | state`.
fn planned(rows: &[&str]) -> Plan {
    let rows: String = rows.iter().map(|row| format!("| {row} | 3 |\n")).collect();
    Plan::from(
        format!(
            "| task | owner | after | state | points |\n|---|---|---|---|---|\n{rows}"
        )
        .as_str(),
    )
}

/// What `after`, written over `before` as the plan of T-0001, says that only `co` may, by row id, with the line as it
/// should read; `T-0002` has the rows `others`.
fn typed(
    before: &[&str],
    after: &[&str],
    others: &[&str],
) -> Vec<(String, Vec<Untyped>, Option<String>)> {
    let other = Arc::new(planned(others));
    let plans = |task: &str| {
        Ok::<_, Infallible>(if task == "T-0002" {
            other.clone()
        } else {
            Arc::default()
        })
    };
    let Ok(typed) = planned(after).typed(&planned(before), "T-0001", plans);
    typed
        .into_iter()
        .map(|one| (one.id, one.why, one.line))
        .collect()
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
        "Till | dev-1 | any | done (but for the lid)",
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
        (row.to_owned(), vec![why], Some(format!("| {line} | 3 |")))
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

/// What a hand write that states `cell` of a row is told.
fn unknown(cell: &str) -> Untyped {
    Untyped::State(StateCell::try_from(cell).expect_err("no known form"))
}

/// Breaks: let a row of an unknown state through, or refuse `held (<why>)` or a closed row; let a take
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
        "Lamp | dev-1 | any | held (the paint dries)".to_owned(),
        "Door the old | dev-1 | any | open".to_owned(),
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
        "Lamp | dev-1 | any | held (the paint dries)".to_owned(),
        "Door the new | dev-1 | any | open".to_owned(),
        format!("Gate | {took} | any | open"),
        "Shelf | dev-1 | any | open".to_owned(),
        "Porch | whoever comes first | any | open".to_owned(),
        "Roof | dev-1 | any | dropped".to_owned(),
        "Kiln again | free (developer) | any | open".to_owned(),
        format!("Rail | {took} | any | open"),
        "Rail | dev-2 | any | open".to_owned(),
        format!("Oven | {took} | any | done"),
        format!("Oven anew | {took} | any | open"),
        "Mill anew | dev-2 (took; was free (developer)) | any | open".to_owned(),
    ];
    let [before, after] = [&before[..], &after[..]]
        .map(|rows| rows.iter().map(String::as_str).collect::<Vec<_>>());
    let line = |text: &str| Some(format!("| {text} | 3 |"));

    assert_eq!(
        typed(&before, &after, &[]),
        [
            ("Cart".to_owned(), vec![unknown("waiting")], None),
            ("Till".to_owned(), vec![unknown("in review")], None),
            ("Sign".to_owned(), vec![unknown("parked till Monday")], None),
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
/// request or a run; mend one fault of a row alone.
#[test]
fn an_after_cell_names_only_what_co_can_watch() {
    let before = ["Core | dev-1 | any | open"];
    let after = [
        "Core | dev-1 | any | open",
        "Cart | dev-1 | Core, T-0002 Ink, Q-0012, run 128, https://github.com/acme/shop/pull/7 | open",
        "Till | dev-1 | Core, the paint dries | open",
        "Sign | dev-1 | owner | open",
        "Lamp | dev-1 | T-0002 Quill | open",
        "Rack | dev-1 | Core, the rain stops | waiting",
        "Mast | dev-1 | 2026-12-31 | open",
        "Keel | dev-1 | Core and Till | open",
    ];
    let cell = |text: &str| Some(format!("| {text} | 3 |"));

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
                    unknown("waiting"),
                    Untyped::Unnamed("the rain stops".to_owned())
                ],
                None
            ),
            (
                "Mast".to_owned(),
                vec![Untyped::Unnamed("2026-12-31".to_owned())],
                cell("Mast | dev-1 | any | open")
            ),
            (
                "Keel".to_owned(),
                vec![Untyped::Unnamed("Core and Till".to_owned())],
                cell("Keel | dev-1 | any | open")
            ),
        ]
    );
}

/// Breaks: let a new hold through; lose what it names, or what `after` names beside it; or refuse one that stands as it
/// stood, whose row changes in another cell.
#[test]
fn a_new_hold_is_a_name_in_after() {
    let old = "Mark | dev-1 | any | held (the paint dries)";
    let before = ["Lamp | dev-1 | any | open", old];
    let hold = |state: &str| {
        typed(
            &before,
            &[&format!("Lamp | dev-1 | any | {state}"), old],
            &[],
        )
    };
    let endless = |owner| [("Lamp".to_owned(), vec![Untyped::Endless { owner }], None)];
    for state in [
        "held (the trials end first)",
        "held (until 2126-12-31)",
        "held (until Door is done)",
    ] {
        assert_eq!(hold(state), endless(false), "{state}");
    }
    assert_eq!(hold("held (the owner looks at the page)"), endless(true));
    for (words, name) in [
        (
            "https://github.com/o/r/pull/1 merges first",
            "https://github.com/o/r/pull/1",
        ),
        ("Q-0001, which the owner answers", "Q-0001"),
        ("until release:o/r@v1.2 is out", "release:o/r@v1.2"),
        ("until run 128 is over", "run 128"),
    ] {
        let line = |after: &str| Some(format!("| Lamp | dev-1 | {after} | open | 3 |"));
        let held = |line| [("Lamp".to_owned(), vec![Untyped::Held], line)];
        assert_eq!(
            hold(&format!("held ({words})")),
            held(line(name)),
            "{words}"
        );
        let beside = format!("Lamp | dev-1 | Mark, {name} | held ({words})");
        let both = line(&format!("Mark, {name}"));
        assert_eq!(typed(&before, &[&beside, old], &[]), held(both), "{words}");
        let mark = format!("Lamp | dev-1 | Mark | held ({words})");
        let both = line(&format!("Mark, {name}"));
        assert_eq!(typed(&before, &[&mark, old], &[]), held(both), "{words}");
    }
    let edited = "Mark | dev-2 | any | held (the paint dries)";
    assert_eq!(typed(&before, &[before[0], edited], &[]), []);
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
        "Till | dev-2 | run 128 | open",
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
            (
                "Lamp".to_owned(),
                vec![Untyped::Twice("Lamp".to_owned())],
                None
            ),
            (
                "Lamp".to_owned(),
                vec![Untyped::Twice("Lamp".to_owned())],
                None
            ),
        ]
    );
}

/// Breaks: let an unknown state into a table without `after`, or let a write take `after` out of a table; set a row's
/// table beside the first table under its heading; refuse a finished row moved to a table without `after`.
#[test]
fn a_table_without_after_takes_the_same_states_and_keeps_after_once_it_has_it() {
    let old = Plan::from(
        "## Rows\n\n| task | owner | state |\n|---|---|---|\n| Cart | dev-1 | open |\n",
    );
    let waits = Plan::from(
        "## Rows\n\n| task | owner | state |\n|---|---|---|\n| Cart | dev-1 | waiting on the paint |\n",
    );
    let none = |_: &str| Ok::<_, Infallible>(Arc::<Plan>::default());
    let Ok(typed) = waits.typed(&old, "T-0001", none);
    let told: Vec<Vec<Untyped>> = typed.into_iter().map(|one| one.why).collect();
    assert_eq!(told, [vec![unknown("waiting on the paint")]]);

    let with = Plan::from(
        "## Rows\n\n| task | owner | after | state |\n|---|---|---|---|\n| Cart | dev-1 | any | open |\n",
    );
    let Ok(typed) = old.typed(&with, "T-0001", none);
    let told: Vec<(String, Vec<Untyped>)> =
        typed.into_iter().map(|one| (one.id, one.why)).collect();
    assert_eq!(told, [("Rows".to_owned(), vec![Untyped::Lost("after")])]);

    let two = |state: &str| {
        Plan::from(
            format!(
                "## Rows\n\n| task | owner | state |\n|---|---|---|\n| Cart | dev-1 | open |\n\n\
                 | task | owner | after | points | state |\n|---|---|---|---|---|\n| Bolt | dev-1 | any | 3 | {state} |\n"
            )
            .as_str(),
        )
    };
    let Ok(typed) = two("held (until run 128)").typed(&two("open"), "T-0001", none);
    let lines: Vec<Option<String>> = typed.into_iter().map(|one| one.line).collect();
    assert_eq!(
        lines,
        [Some("| Bolt | dev-1 | run 128 | 3 | open |".to_owned())]
    );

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

/// Breaks: compare a row with the first of its word; let a taken row leave while another of its word stays.
#[test]
fn taken_rows_of_one_word_are_compared_by_their_whole_first_cell() {
    let table = |header: &str, rows: &[&str]| {
        let rule = "---|".repeat(header.split('|').count());
        Plan::from(format!("| {header} |\n|{rule}\n{}", rows.join("\n")).as_str())
    };
    let was = table(
        "task | owner | after | points",
        &[
            "| Done on Monday: the shelf | dev-1 (took; was free (developer)) | any | 3 |",
            "| Done on Friday: the lamp | dev-2 (took; was free (developer)) | any | 3 |",
        ],
    );
    let with_state = |rows: &[&str]| table("task | owner | after | points | state", rows);
    let shelf = "| Done on Monday: the shelf | dev-1 (took; was free (developer)) | any | 3 | open |";
    let lamp = "| Done on Friday: the lamp | dev-2 (took; was free (developer)) | any | 3 | open |";
    let none = |_: &str| Ok::<_, Infallible>(Arc::<Plan>::default());

    let Ok(typed) = with_state(&[shelf, lamp]).typed(&was, "T-0001", none);
    assert_eq!(typed, []);

    let Ok(typed) = with_state(&[shelf]).typed(&was, "T-0001", none);
    let told: Vec<(String, Vec<Untyped>)> =
        typed.into_iter().map(|one| (one.id, one.why)).collect();
    assert_eq!(told, [("Done".to_owned(), vec![Untyped::Left])]);
}

/// Breaks: let a new or a changed open row stand in a table without `state`; refuse a write that touches no row of one.
#[test]
fn a_table_of_open_rows_has_a_column_for_their_state() {
    let plan = |shelf: &str, more: &str| {
        Plan::from(
            format!("## Rows\n\n| task | owner |\n|---|---|\n| Shelf {shelf} | dev-1 |\n{more}\n\n## Notes\n\nNone.\n")
                .as_str(),
        )
    };
    let none = |_: &str| Ok::<_, Infallible>(Arc::<Plan>::default());
    let told = |after: Plan, before: &Plan| {
        let Ok(typed) = after.typed(before, "T-0001", none);
        typed
            .into_iter()
            .map(|one| (one.id, one.why))
            .collect::<Vec<_>>()
    };
    let before = plan("of oak", "");
    let stateless = [("Rows".to_owned(), vec![Untyped::Stateless])];

    assert_eq!(
        told(
            plan("of oak", "| Lamp | dev-1 |\n| Vase | dev-1 |"),
            &before
        ),
        stateless
    );
    assert_eq!(told(plan("of pine", ""), &before), stateless);
    let noted = Plan::from(
        "## Rows\n\n| task | owner |\n|---|---|\n| Shelf of oak | dev-1 |\n\n## Notes\n\nOne.\n",
    );
    assert_eq!(told(noted, &before), []);

    let bare = Plan::from("| Task | Owner |\n|---|---|\n| Shelf | dev-1 |\n");
    let unheaded = [("`| task | owner |`".to_owned(), vec![Untyped::Stateless])];
    assert_eq!(told(bare, &Plan::from("")), unheaded);
}

/// Break: read a plan that does not read as one with no rows.
#[test]
fn a_plan_that_does_not_read_ends_the_check_with_its_fault() {
    let after = planned(&["Cart | dev-1 | T-0002 Ink | open"]);
    let fault = "the plan of T-0002 does not read";
    assert_eq!(
        after.typed(&planned(&[]), "T-0001", |_| Err(fault)),
        Err(fault)
    );
}
/// A row a hand write adds or changes says how much work it is, in a number of the scale; one from before the column was
/// there stays without it until it changes, and none gives its number up, nor a table its column. Breaks: ask an
/// untouched row for its points, or let a new or a changed one go without; take a number off the scale; let a table lose
/// `points`; read a finished row's points for those of a new row of its word.
#[test]
fn a_new_row_says_how_much_work_it_is() {
    let table = |rows: &[&str]| {
        let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
        Plan::from(
            format!("## Rows\n\n| task | owner | after | points | state |\n|---|---|---|---|---|\n{rows}").as_str(),
        )
    };
    let told = |after: &Plan, before: &Plan| -> Vec<(String, Vec<String>)> {
        let Ok(typed) = after.typed(before, "T-0001", |_| {
            Ok::<_, Infallible>(Arc::<Plan>::default())
        });
        let texts = |why: Vec<Untyped>| why.iter().map(ToString::to_string).collect();
        typed
            .into_iter()
            .map(|one| (one.id, texts(one.why)))
            .collect()
    };
    let before = table(&[
        "Core | dev-1 | any |  | open",
        "Dome | dev-1 | any |  | open",
        "Mark | dev-1 | any | 3 | open",
        "Lamp | dev-1 | any | 3 | open",
        "Kiln | dev-1 | any |  | done",
    ]);
    let after = table(&[
        "Core | dev-1 | Mark |  | open",
        "Dome | dev-1 | any |  | open",
        "Mark | dev-1 | any |  | open",
        "Lamp | dev-1 | any | 34 | open",
        "Kiln | dev-1 | any |  | open",
        "Sign | dev-1 | any |  | open",
        "Roof | dev-1 | any | 4 | open",
        "Gate | dev-1 | any | 0 | open",
        "Vane | dev-1 | any |  | dropped",
    ]);
    let scale = "0, 1, 2, 3, 5, 8, 13, 21, 34";
    let missing = || {
        vec![format!(
            "its cell `points` says not how much work it is: {scale}."
        )]
    };
    assert_eq!(
        told(&after, &before),
        [
            ("Core".to_owned(), missing()),
            ("Mark".to_owned(), missing()),
            ("Kiln".to_owned(), missing()),
            ("Sign".to_owned(), missing()),
            (
                "Roof".to_owned(),
                vec![format!("its cell `points`: `4` is none of {scale}.")]
            ),
        ]
    );
    let points: Vec<Option<u8>> = after
        .rows()
        .iter()
        .map(|row| row.points.map(u8::from))
        .collect();
    assert_eq!(
        points,
        [None, None, None, Some(34), None, None, None, Some(0), None]
    );

    let without = Plan::from(
        "## Rows\n\n| task | owner | after | state |\n|---|---|---|---|\n| Core | dev-1 | any | open |\n",
    );
    let lost = "the table loses its column `points`.".to_owned();
    assert_eq!(told(&without, &before), [("Rows".to_owned(), vec![lost])]);
    assert_eq!(
        told(&without, &Plan::from("")),
        [("Core".to_owned(), missing())]
    );
}

/// Breaks: read the cells by their place; or take empty cells for words.
#[test]
fn a_row_says_in_plain_words_what_it_is_beside_columns_that_nobody_reads() {
    let text = "| task | what | mood | owner | why | gives | points | state |\n|---|---|---|---|---|---|---|---|\n\
                | Till | You pay by card. | glad | dev-1 | Coins ran out. | | 5 | open |\n\
                | Menu | | | dev-2 | It was long. | | 3 | open |\n";
    let rows = Plan::from(text).rows();
    let plain = Plain {
        what: "You pay by card.".to_owned(),
        why: Some("Coins ran out.".to_owned()),
        gives: None,
    };
    assert_eq!(rows[0].plain, Some(plain));
    assert_eq!(
        (rows[0].owner.as_str(), rows[0].state.as_deref()),
        ("dev-1", Some("open"))
    );
    assert_eq!(rows[0].points.map(u8::from), Some(5));
    assert_eq!(rows[1].plain, None);
}

/// Breaks: keep a plan past a change of its file, and the new row is not seen; or read it at each ask, and the second is
/// another one.
#[test]
fn a_store_reads_a_plan_again_only_once_its_file_changed() {
    let folder = TaskFolder::open();
    let store = ReadStore::folder(folder.root());
    let plan = |rows: &str| format!("| task | owner | state |\n|---|---|---|\n{rows}");
    let ids = |plan: &Plan| {
        plan.rows()
            .iter()
            .map(|row| row.id().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(
        store
            .plan("T-0001")
            .expect("no file, no rows")
            .every()
            .is_empty()
    );
    let file = folder
        .root()
        .join("T-0001")
        .join(TaskFile::Plan.to_string());
    fs::create_dir_all(folder.root().join("T-0001")).expect("the task's folder");
    fs::write(&file, plan("| Till | dev-1 | open |\n")).expect("the plan");
    let first = store.plan("T-0001").expect("the plan");
    assert_eq!(ids(&first), ["Till"]);
    assert!(Arc::ptr_eq(
        &first,
        &store.plan("T-0001").expect("the same plan")
    ));
    fs::write(
        &file,
        plan("| Till | dev-1 | open |\n| Menu | dev-2 | open |\n"),
    )
    .expect("the plan");
    assert_eq!(
        ids(&store.plan("T-0001").expect("the plan")),
        ["Till", "Menu"]
    );
}

/// Break: let go of the kept plans between the look and the read, and two threads each read a plan of their own.
#[test]
fn threads_that_ask_for_a_plan_at_once_share_one_read() {
    const ASKERS: usize = 8;
    let folder = TaskFolder::open();
    let text = format!(
        "| task | owner | state |\n|---|---|---|\n{}",
        "| Till | dev-1 | open |\n".repeat(500)
    );
    let ids: Vec<String> = (1..=50).map(|number| format!("T-{number:04}")).collect();
    for id in &ids {
        fs::create_dir_all(folder.root().join(id)).expect("the task's folder");
        fs::write(
            folder.root().join(id).join(TaskFile::Plan.to_string()),
            &text,
        )
        .expect("the plan");
    }
    let store = ReadStore::folder(folder.root());
    let together = Barrier::new(ASKERS);
    let ask = || -> Vec<Arc<Plan>> {
        let plan = |id: &String| {
            together.wait();
            store.plan(id).expect("the plan")
        };
        ids.iter().map(plan).collect()
    };
    let asked: Vec<Vec<Arc<Plan>>> = thread::scope(|scope| {
        let askers: Vec<_> = (0..ASKERS).map(|_| scope.spawn(ask)).collect();
        askers
            .into_iter()
            .map(|asker| asker.join().expect("a thread"))
            .collect()
    });
    for plans in &asked[1..] {
        assert!(
            plans
                .iter()
                .zip(&asked[0])
                .all(|(one, other)| Arc::ptr_eq(one, other))
        );
    }
}
