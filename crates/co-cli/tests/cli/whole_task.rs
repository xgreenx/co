//! What belongs to a row and what to its whole task: a question and points to the one, a sum and decisions to the other.

use std::fs;

use crate::held_but::Case;

/// The head of a plan's rows.
const HEAD: &str = "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n";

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

/// Breaks: ask a question of a whole task, from a member, from the manager or on the owner's list; or refuse it without
/// the rows it can be asked of.
#[test]
fn a_question_is_never_asked_of_a_whole_task() {
    let case = Case::new();
    case.plans();
    let ask = |about: &str| ["ask", about, "Which colour?", "--why", "Both fit."].map(str::to_owned);
    let wait = |about: &str| {
        let words = [
            "wait",
            "add",
            "Choose a colour",
            "--act",
            "Say the colour",
            "--task",
            about,
            "--step",
            "Building",
            "--why",
            "Both fit.",
        ];
        words.map(str::to_owned)
    };
    for (member, args) in [
        ("dev-1", ask(&case.task).to_vec()),
        ("manager", wait(&case.task).to_vec()),
    ] {
        let why = case.refused(member, &args.iter().map(String::as_str).collect::<Vec<_>>());
        for key in ["Fee", "Page", "Docs"].map(|row| format!("{}/{row}", case.task)) {
            assert!(why.contains(&key), "{member}: {key} is not named: {why}");
        }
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
    case.co("team-lead", &case.planning(&with).each_ref().map(String::as_str));

    let changed = with.replace("Fee: its part", "Fee: its other part");
    let why = case.refused("team-lead", &case.planning(&changed).each_ref().map(String::as_str));
    assert!(why.contains("Fee") && !why.contains("Menu"), "{why}");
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
    let done = |key: &str, points: &str, state: &str| row(key, points).replace("| open |", &format!("| {state} |"));
    let rows =
        row("Fee", "3") + &row("Page", "3") + &done("Docs", "4", "done") + &done("Till", "5", "dropped (no use)");
    let shown = screen(&rows);
    let line = "\nsubtasks, 2 open with 6 points, 1 done with 4 points\n";
    assert!(shown.contains(line), "{shown}");
    let shown = screen(&(rows + &row("Menu", "")));
    let line = "\nsubtasks, 3 open with 6 points, 1 of them without points, 1 done with 4 points\n";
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
