//! What belongs to a row and what to its whole task: a question and points to the one, a sum and decisions to the other.

use std::fs;

use crate::held_but::Case;

/// The head of a plan's rows.
const HEAD: &str =
    "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n";

/// A free row `key` of `points`.
fn row(key: &str, points: &str) -> String {
    format!("| {key}: its part | free (developer) |  | {points} |  | open |\n")
}

impl Case {
    fn saved(&self, name: &str, text: &str) -> String {
        let path = self.home.path().join(name);
        fs::write(&path, text).expect("a file");
        path.display().to_string()
    }

    /// `co plan` that writes `rows` as the task's plan.
    fn planning(&self, rows: &str) -> [String; 7] {
        let base = self.saved("base.md", &self.folder.file(&self.task, "plan.md"));
        let body = self.saved("plan.md", &format!("{HEAD}{rows}"));
        [
            "plan",
            &self.task,
            "plan.md",
            "--body-file",
            &body,
            "--base-file",
            &base,
        ]
        .map(str::to_owned)
    }
}

/// Breaks: take an open row without points; or refuse a plan for a row that had none before and stays as it was.
#[test]
fn a_new_or_changed_row_needs_its_points_and_an_old_one_does_not() {
    let case = Case::new();
    let old = row("Fee", "") + &row("Page", "1");
    let path = case.folder.root().join(&case.task).join("plan.md");
    fs::write(path, format!("{HEAD}{old}")).expect("a plan");

    let why = case.refused(
        "team-lead",
        &case
            .planning(&(old.clone() + &row("Menu", "")))
            .each_ref()
            .map(String::as_str),
    );
    assert!(
        why.contains("Menu") && why.contains("points") && !why.contains("Fee"),
        "{why}"
    );
    let with = old + &row("Menu", "3");
    case.co(
        "team-lead",
        &case.planning(&with).each_ref().map(String::as_str),
    );

    let changed = with.replace("Fee: its part", "Fee: its other part");
    let why = case.refused(
        "team-lead",
        &case.planning(&changed).each_ref().map(String::as_str),
    );
    assert!(why.contains("Fee") && !why.contains("Menu"), "{why}");
}

/// Breaks: take a new row without plain words; ask a row that stood before for them, once it changes; ask in a table without their columns; or let
/// the columns go.
#[test]
fn a_new_row_says_in_plain_words_what_it_does() {
    let case = Case::new();
    let head = HEAD
        .replace("feature |", "feature | what | why | gives |")
        .replace("---|\n", "---|---|---|---|\n");
    let row = |key: &str, what: &str| {
        format!(
            "| {key}: its part | free (developer) |  | 1 |  | {what} |  |  | open |\n"
        )
    };
    let path = case.folder.root().join(&case.task).join("plan.md");
    let old = row("Fee", "");
    fs::write(&path, format!("{head}{old}")).expect("a plan");
    let base = case.saved("base.md", &format!("{head}{old}"));
    let plan = |text: String| {
        let body = case.saved("plan.md", &text);
        [
            "plan",
            &case.task,
            "plan.md",
            "--body-file",
            &body,
            "--base-file",
            &base,
        ]
        .map(str::to_owned)
    };
    let refused =
        |text| case.refused("team-lead", &plan(text).each_ref().map(String::as_str));

    let why = refused(format!("{head}{old}{}", row("Menu", "")));
    assert!(
        why.contains("Menu") && why.contains("`what` is empty") && !why.contains("Fee"),
        "{why}"
    );
    let why = refused(format!(
        "{HEAD}| Fee: its part | free (developer) |  | 1 |  | open |\n"
    ));
    assert!(why.contains("loses its column `what`"), "{why}");
    let changed = old.replace("its part", "its other part");
    let whole = plan(format!(
        "{head}{changed}{}",
        row("Menu", "You see what we sell.")
    ));
    case.co("team-lead", &whole.each_ref().map(String::as_str));
}

/// Breaks: add up all rows as one; count a dropped one; or take an open row without points for one of none.
#[test]
fn a_task_s_screen_sums_the_points_of_its_rows() {
    let case = Case::new();
    let screen = |rows: &str| {
        let path = case.folder.root().join(&case.task).join("plan.md");
        fs::write(path, format!("{HEAD}{rows}")).expect("a plan");
        case.co("manager", &["task", "show", &case.task])
    };
    let done = |key: &str, points: &str, state: &str| {
        row(key, points).replace("| open |", &format!("| {state} |"))
    };
    let rows = row("Fee", "3")
        + &row("Page", "3")
        + &done("Docs", "8", "done")
        + &done("Till", "5", "dropped");
    let shown = screen(&rows);
    let line = "\nsubtasks, 2 open with 6 points, 1 done with 8 points\n";
    assert!(shown.contains(line), "{shown}");
    let shown = screen(&(rows + &row("Menu", "")));
    let line = "\nsubtasks, 3 open with 6 points, 1 of them without points, 1 done with 8 points\n";
    assert!(shown.contains(line), "{shown}");
}

/// Breaks: show a row's decision as the whole task's; or none.
#[test]
fn a_task_s_screen_shows_the_decisions_for_all_of_it() {
    let case = Case::new();
    case.plans();
    let shown = || case.co("manager", &["task", "show", &case.task]);
    assert!(!shown().contains("decisions for all of it"), "{}", shown());
    for (source, settles, rows) in [
        ("chat:1", "The page is blue.", "all"),
        ("chat:2", "The fee is flat.", "Fee"),
    ] {
        let args = [
            "decision",
            "add",
            "--said",
            "2026-12-17T10:00Z",
            "--source",
            source,
            "--settles",
            settles,
            "--words",
            settles,
            "--task",
            &case.task,
            "--for",
            "task",
            "--rows",
            rows,
            "--ends",
            "task",
            "--replaces",
            "none",
            "--feature",
            "none",
        ];
        case.co("manager", &args);
    }
    let shown = shown();
    assert!(
        shown.contains("\ndecisions for all of it\n  P-0001: The page is blue.\n"),
        "{shown}"
    );
    assert!(!shown.contains("The fee is flat."), "{shown}");
}
