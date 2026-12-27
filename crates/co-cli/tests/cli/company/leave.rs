//! `co leave`: a row let go.

use super::*;

/// Break: name the next piece at a finish alone, and a member that let its row go rests with nothing.
#[test]
fn a_member_that_lets_a_row_go_hears_its_next_piece() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan(
        "| task | owner | state |\n|---|---|---|\n| A. the docs | dev-9 | open |\n",
    );
    let task = &case.task;
    let taken = case.co("dev-9", &["take", task, "A"], "");
    assert_eq!(taken.code, Some(0), "{}", taken.err);
    let row = format!("{task}/A");
    let question = [
        "leave",
        &row,
        "Which docs?",
        "--why",
        "There are two.",
        "--no-clone",
    ];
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

/// Breaks: ask a row given back for a question or a summary; let one that waits go without them; take both at once; or keep
/// from the next member that the open request is theirs.
#[test]
fn a_row_is_given_back_with_one_sentence() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. the docs | free (developer) | open |\n");
    let task = &case.task;
    let taken = case.co("dev-9", &["take", task, "A"], "");
    assert_eq!(taken.code, Some(0), "{}", taken.err);
    let row = format!("{task}/A");
    let bare = case.co("dev-9", &["leave", &row], "");
    assert_eq!(bare.code, Some(2), "{}", bare.err);
    for needed in ["<WHAT>", "--why", "--done", "--clone"] {
        assert!(bare.err.contains(needed), "{needed}: {}", bare.err);
    }
    let both = case.co(
        "dev-9",
        &["leave", &row, "Which docs?", "--back", "The door."],
        "",
    );
    assert_eq!(both.code, Some(2), "{}", both.err);
    let back = case.co(
        "dev-9",
        &["leave", &row, "--back", "The door comes first."],
        "",
    );
    assert_eq!(back.code, Some(0), "{}", back.err);
    let said = format!("{task} row A is given back, and it is offered now.\n");
    assert!(back.out.starts_with(&said), "{}", back.out);
    case.hire("dev-10", "developer");
    let next = case.co("dev-10", &["take", task, "A"], "");
    assert!(
        next.out
            .contains("dev-9 gave it back: The door comes first.\n"),
        "{}{}",
        next.out,
        next.err
    );
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    let its_row = PrRow {
        url: pull(URL).into(),
        row: "A".to_owned(),
        beside: Vec::new(),
    };
    for body in [Body::from(linked), Body::from(its_row)] {
        let written = case
            .folder
            .append(task, &session("local_dev-10"), body, None);
        written.expect("dev-10's open request for the row");
    }
    let named = [
        "leave",
        &row,
        "--back",
        "Another row comes first.",
        "--request",
        "dev-9",
    ];
    let back = case.co("dev-10", &named, "");
    assert_eq!(back.code, Some(0), "{}", back.err);
    let next = case.co("dev-9", &["take", task, "A"], "");
    let yours = format!("  {URL} is yours now: ");
    assert!(next.out.contains(&yours), "{}{}", next.out, next.err);
}
