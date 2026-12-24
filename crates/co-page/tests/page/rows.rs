//! `page.rows`: how far each row of a plan is, what it comes after, and what stays off the page.

use std::sync::Arc;

use co_core::daemon::Serves as _;
use co_page::plans::RowState;
use co_page::rows::{Ask, PlanRow, Rows, TaskPlan};
use co_shown::Line;

use crate::day::{Page, at, created, taken};
use crate::tasks::{plan, texts};

/// A plan of `rows`, each `task | owner | runs in parallel with | state`.
fn ordered(rows: &[&str]) -> String {
    let head = "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n";
    let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
    format!("# Plan\n\n{head}{rows}")
}

impl Page {
    /// The route's answer for `task` over this company.
    fn rows(&self, task: &str) -> Result<Vec<PlanRow>, String> {
        let route = TaskPlan {
            store: Arc::clone(self.store().reading()),
            staff: Arc::clone(&self.days.staff),
            screens: Arc::clone(&self.days.screens),
        };
        let ask = Ask {
            task: task.parse().expect("a task"),
        };
        let answer = route.serve(ask).map_err(|refusal| refusal.to_string());
        answer.map(|Rows { rows }| rows)
    }
}

/// `lines` with a space between two.
fn words(lines: &[Line]) -> String {
    lines.iter().map(Line::as_str).collect::<Vec<_>>().join(" ")
}

/// Break: leave out a closed row, take a row beside another for one that waits, or give the second `Cart` the first one's
/// id.
#[test]
fn each_row_says_how_far_it_is_and_which_come_first() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    let rows = [
        "Core the first | dev-1 | any | done",
        "Cart | dev-1 | Till | done",
        "Till | dev-1 | Cart | open",
        "Cart again | free (developer) | after Core and Till | open",
        "Sign | dev-1 | after the paint dries | open",
        "Attic | dev-1 | before Sign | dropped",
    ];
    page.write("T-0001", "plan.md", &ordered(&rows));

    let rows = page.rows("T-0001").expect("the rows");

    assert_eq!(
        texts(rows.iter().map(|row| &row.id)),
        ["Core", "Cart", "Till", "Cart~2", "Sign", "Attic"]
    );
    let states: Vec<RowState> = rows.iter().map(|row| row.state).collect();
    let (done, held, waiting) = (RowState::Done, RowState::Held, RowState::Waiting);
    assert_eq!(states, [done, done, held, waiting, held, RowState::Dropped]);
    let after: Vec<String> = rows.iter().map(|row| words(&row.after)).collect();
    assert_eq!(after, ["", "", "", "Core Till", "", ""]);
    let told: Vec<String> = rows.iter().map(|row| words(&row.words)).collect();
    assert_eq!(told, ["", "", "", "Core and Till", "the paint dries", ""]);
    let owners: Vec<usize> = rows.iter().map(|row| row.owners.len()).collect();
    assert_eq!(owners, [1, 1, 1, 0, 1, 1]);
}

/// A piece waits for no piece that is done with a note behind it, and a plan's word for work holds none back. Breaks: take
/// every row that is not closed for one others wait for; or take `working` for a hold.
#[test]
fn a_row_waits_for_none_that_is_done_with_a_note() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    let rows = [
        "Core | dev-1 | any | done (live since noon)",
        "Cart | dev-1 | after Core | open",
        "Till | dev-1 | any | working",
        "Sign | dev-1 | after Till | in review",
        "Lamp | dev-1 | any | in progress",
    ];
    page.write("T-0001", "plan.md", &ordered(&rows));

    let rows = page.rows("T-0001").expect("the rows");
    let states: Vec<RowState> = rows.iter().map(|row| row.state).collect();
    assert_eq!(
        states,
        [
            RowState::Done,
            RowState::Held,
            RowState::Held,
            RowState::Waiting,
            RowState::Held
        ]
    );
    let card = page.standing().remove(0);
    let holds: Vec<Option<&str>> = card
        .rows
        .iter()
        .map(|row| row.on_hold.as_ref().map(Line::as_str))
        .collect();
    assert_eq!(holds, [None; 4]);
}

/// Break: judge the name alone, so that a row with the secret behind its name still shows that name.
#[test]
fn a_row_whose_words_hold_a_secret_shows_none_of_them() {
    let page = Page::open();
    let secret = format!("npm_{}", "a1B2c3D4e5F6".repeat(3));
    let rows = [
        format!("R1 **The cart reads {secret}.** It keeps its goods. | free (developer) | any | open"),
        format!("R2 **The till counts them.** It reads {secret}. | free (developer) | any | open"),
    ];
    page.write("T-0001", "plan.md", &ordered(&rows.each_ref().map(String::as_str)));

    let rows = page.rows("T-0001").expect("the rows");

    assert_eq!(texts(rows.iter().map(|row| &row.label)), ["-", "-"]);
    assert!(rows.iter().all(|row| row.text.is_none()));
}

/// Break: give the last take of a row whatever its owner cell says, or the first take of two.
#[test]
fn a_row_says_since_when_its_taker_holds_it() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    page.log("T-0001", 1, "local_dev", taken("Cart"));
    page.log("T-0001", 2, "local_dev", taken("Till"));
    page.log("T-0001", 3, "local_dev", taken("Cart"));
    let rows = [
        "**Cart** and more | dev-1 (took; was free (developer)) | any | open",
        "Till | dev-1 | any | open",
        "Sign | dev-1 (took; was free (developer)) | any | open",
    ];
    page.write("T-0001", "plan.md", &ordered(&rows));

    let rows = page.rows("T-0001").expect("the rows");

    let since: Vec<_> = rows.iter().map(|row| row.taken).collect();
    assert_eq!(since, [Some(at(3)), None, None]);
}

/// Break: read a row of another task beside this one as one it waits for, or show one the list holds.
#[test]
fn a_row_of_another_task_comes_first_where_a_clause_says_so() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    let theirs = [
        "Ink | dev-1 | done",
        "Pen | dev-1 | open",
        "Prices | dev-1 | open",
        "Quill | dev-1 | open",
    ];
    page.write("T-0004", "plan.md", &plan(&theirs));
    let rows = [
        "Cart | dev-1 | T-0004 Pen | open",
        "Till | dev-1 | after T-0004 Ink, `till.rs` after T-0004 Pen and T-0004 Ink | open",
        "Sign | dev-1 | after T-0004 Ink to Quill | open",
        "Door | dev-1 | after Quill (T-0004) | open",
    ];
    page.write("T-0001", "plan.md", &ordered(&rows));

    let rows = page.rows("T-0001").expect("the rows");

    let elsewhere = |row: &PlanRow| {
        let first = row.elsewhere.iter();
        let first = first.map(|first| (first.task.to_string(), first.row.as_str().to_owned(), first.state));
        first.collect::<Vec<_>>()
    };
    let ink = ("T-0004".to_owned(), "Ink".to_owned(), RowState::Done);
    let pen = ("T-0004".to_owned(), "Pen".to_owned(), RowState::Waiting);
    let quill = ("T-0004".to_owned(), "Quill".to_owned(), RowState::Waiting);
    let first: Vec<_> = rows.iter().map(elsewhere).collect();
    assert_eq!(
        first,
        [vec![], vec![ink.clone(), pen.clone()], vec![ink, pen, quill], vec![]]
    );
    assert_eq!(words(&rows[3].words), "Quill (T-0004)");
}

/// Break: tell a listed task from one that does not exist, or show a row that names what the list holds.
#[test]
fn what_the_list_holds_looks_like_nothing() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    let theirs = [
        "Ink | dev-1 | done",
        "Prices | dev-1 | open",
        "Pen | dev-1 | open after Prices",
    ];
    page.write("T-0004", "plan.md", &plan(&theirs));
    page.write("T-0008", "plan.md", &plan(&["Cart | dev-1 | open"]));
    page.write(
        "T-0001",
        "plan.md",
        &ordered(&["Cart | dev-1 | after #71 | open", "Till | dev-1 | any | open"]),
    );

    let told = |task: &str| page.rows(task).map(|rows| rows.len());

    let ids = |task: &str| {
        let rows = page.rows(task).expect("the rows");
        texts(rows.iter().map(|row| &row.id)).join(" ")
    };
    assert_eq!((ids("T-0001"), ids("T-0004")), ("Till".into(), "Ink".into()));
    let refused = |task: &str| told(task).expect_err("no task").replace(task, "it");
    assert_eq!(refused("T-0008"), refused("T-0999"));
}
