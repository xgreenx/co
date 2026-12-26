//! `co leave`: a row let go.

use super::*;

/// Break: name the next piece at a finish alone, and a member that let its row go rests with nothing.
#[test]
fn a_member_that_lets_a_row_go_hears_its_next_piece() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. the docs | dev-9 | open |\n");
    let task = &case.task;
    let taken = case.co("dev-9", &["take", task, "A"], "");
    assert_eq!(taken.code, Some(0), "{}", taken.err);
    let row = format!("{task}/A");
    let question = ["leave", &row, "Which docs?", "--why", "There are two.", "--no-clone"];
    let summary = [
        "--done",
        "nothing",
        "--left",
        "all",
        "--tried",
        "nothing",
        "--known",
        "nothing",
        "--changes",
        "which is written",
    ];
    let left = case.co("dev-9", &[&question[..], &summary].concat(), "");
    assert_eq!(left.code, Some(0), "{}", left.err);
    let said = format!("{task} row A is let go; it waits for Q-0001, ");
    assert!(left.out.starts_with(&said), "{}", left.out);
    assert!(left.out.ends_with(&format!("\n{PIECE}\n")), "{}", left.out);
}
