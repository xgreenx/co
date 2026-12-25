//! What belongs to a row and not to its task: a question, and the points.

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
    let with = old.clone() + &row("Menu", "3");
    case.co("team-lead", &case.planning(&with).each_ref().map(String::as_str));

    let changed = with.replace("Fee: its part", "Fee: its other part");
    let why = case.refused("team-lead", &case.planning(&changed).each_ref().map(String::as_str));
    assert!(why.contains("Fee") && !why.contains("Menu"), "{why}");
}
