//! The steps of a plan's rows, as `steps.jsonl` holds them.

use std::fs;

use co_fixtures::tasks::{TaskFolder, session};
use co_store::steps::{RowSteps, StepList, StepsError};

const AT: &str = "2026-12-25T20:00:00+00:00";

fn line(row: &str, body: &str) -> String {
    format!(r#"{{"at":"{AT}","session":"local_a","row":"{row}",{body}}}"#)
}

/// Breaks: fail on a kind or a longer step of a later version, or on a line cut short; or give one row the steps of another.
#[test]
fn the_steps_of_a_row_are_its_last_list_with_the_marks_of_the_steps_that_stayed() {
    let folder = TaskFolder::open();
    let task = folder.create("Menu", &session("local_manager")).id;
    let file = folder.root().join(&task).join("steps.jsonl");
    let lines = [
        line("Menu", r#""kind":"written","steps":["draw it","print it","see it"]"#),
        line("Menu", r#""kind":"done","step":"draw it""#),
        line("Menu", r#""kind":"done","step":"print it""#),
        line("Fee", &format!(r#""kind":"written","steps":["{}"]"#, "x".repeat(201))),
        line("Menu", r#""kind":"of_a_later_co","weight":3"#),
        line("Menu", r#""kind":"written","steps":["price it","draw it","see it"]"#),
    ];
    fs::write(&file, format!("{}\n{{\"at\":", lines.join("\n"))).expect("the steps");

    let rows = RowSteps::of(folder.store().reading().as_ref(), &task).expect("they read");
    let menu = rows.of_row("Menu").expect("its steps");
    let stand: Vec<(String, bool)> = menu
        .iter()
        .map(|step| (step.text.to_string(), step.mark.is_some()))
        .collect();
    let step = |text: &str, done| (text.to_owned(), done);
    assert_eq!(
        stand,
        [step("price it", false), step("draw it", true), step("see it", false)]
    );
    assert_eq!((menu.to_string().as_str(), menu.done(), menu.all()), ("1 of 3", 1, 3));
    assert_eq!(rows.of_row("Fee").map(ToString::to_string).as_deref(), Some("0 of 1"));
    assert_eq!(rows.of_row("Till"), None);

    fs::write(&file, "no row\n").expect("the steps");
    let error = RowSteps::of(folder.store().reading().as_ref(), &task).expect_err("no row");
    assert!(matches!(error, StepsError::Unread { line: 1, .. }), "{error}");
}

/// Breaks: take two steps with one text, or a step of any length.
#[test]
fn a_list_has_a_step_for_each_line_and_each_once() {
    let list: StepList = "- draw it\n\n  print it\n".parse().expect("a list");
    let steps: Vec<String> = list.iter().map(ToString::to_string).collect();
    assert_eq!(steps, ["draw it", "print it"]);
    let twice = "draw it\n- draw it".parse::<StepList>().expect_err("one step twice");
    assert_eq!(twice.to_string(), "two steps say the same: draw it");
    assert!("x".repeat(200).parse::<StepList>().is_ok());
    assert!("x".repeat(201).parse::<StepList>().is_err());
}
