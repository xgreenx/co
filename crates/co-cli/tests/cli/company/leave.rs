//! `co leave`: a row let go.

use super::*;

/// Breaks: name the next piece at a finish alone, and a member that let its row go rests with nothing; ask for more
/// than where the work stands; or let the row go without a word though nobody stores the conversation.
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
    let silent = case.co("dev-9", &question, "");
    assert_eq!(silent.code, Some(1), "{}", silent.out);
    assert!(silent.err.contains("--done"), "{}", silent.err);
    let question = [&question[..], &["--done", "nothing"]].concat();
    let left = case.co("dev-9", &question, "");
    assert_eq!(left.code, Some(0), "{}", left.err);
    let said = format!("{task} row A is let go; it waits for Q-0001, ");
    assert!(left.out.starts_with(&said), "{}", left.out);
    assert!(left.out.ends_with(&format!("\n{PIECE}\n")), "{}", left.out);
}

/// Break: name a part of which nothing is said, or leave out one that is.
#[test]
fn a_take_prints_what_is_known_of_a_row_let_go() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-10", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. the docs | free (developer) | open |\n");
    let left = Left {
        name: "dev-9".to_owned(),
        row: "A".to_owned(),
        waits: Vec::new(),
        branch: None,
        done: "the first page".to_owned(),
        left: String::new(),
        tried: String::new(),
        known: "the second one is long".to_owned(),
        changes: String::new(),
        because: Some("rested for a day".to_owned()),
        back: None,
        handed_on: BTreeMap::new().into(),
    };
    let task = &case.task;
    let written = case
        .folder
        .append(task, &session("local_dev-9"), left.into(), None);
    written.expect("the row given back");
    let next = case.co("dev-10", &["take", task, "A"], "");
    let told = "dev-9 had it and rested for a day. What `co` knows of the work:\n  Done: the first page\n  \
                Known from the work: the second one is long\n";
    assert!(next.out.contains(told), "{}{}", next.out, next.err);
}

/// Breaks: print what a member said as it let its row go beside the summary that is made of it, or beside a newer one; or
/// leave a line with a colon that nothing follows.
#[test]
fn a_take_prints_what_a_member_said_of_its_row_once() {
    let case = Case::new();
    let _post = case.daemon();
    for name in ["dev-9", "dev-10"] {
        case.hire(name, "developer");
    }
    let free = "| task | owner | state |\n|---|---|---|\n| A. the docs | free (developer) | open |\n";
    case.plan(free);
    let task = &case.task;
    let take = |name: &str| {
        let taken = case.co(name, &["take", task, "A"], "");
        assert_eq!(taken.code, Some(0), "{}", taken.err);
        taken.out
    };
    take("dev-9");
    let left = Left {
        name: "dev-9".to_owned(),
        row: "A".to_owned(),
        waits: Vec::new(),
        branch: None,
        done: "the first page".to_owned(),
        left: "the second page".to_owned(),
        tried: String::new(),
        known: String::new(),
        changes: String::new(),
        because: None,
        back: None,
        handed_on: BTreeMap::new().into(),
    };
    let written = case
        .folder
        .append(task, &session("local_dev-9"), left.into(), None);
    written.expect("the row let go");
    fs::write(case.path("plan.md"), free).expect("the row free again");

    let told = take("dev-10");
    let heading = "dev-9 let it go; its summary stands below.\n";
    assert!(told.contains(heading), "{told}");
    let summary = ":\nDone: the first page\nLeft: the second page\n";
    assert!(told.contains(summary), "{told}");
    assert_eq!(told.matches("the first page").count(), 1, "{told}");

    let writes = ["summary", task, "A", "--body-file", "-"];
    let wrote = case.co("dev-10", &writes, "Both pages stand.\n");
    assert_eq!(wrote.code, Some(0), "{}", wrote.err);
    let told = take("dev-10");
    assert!(told.contains(":\nBoth pages stand.\n"), "{told}");
    assert!(told.contains(heading), "{told}");
    assert!(!told.contains("the first page"), "{told}");
}

/// Breaks: ask a row given back for a question; let one that waits go without its question, or ask for a summary of it; take
/// both at once; or keep from the next member that the open request is theirs.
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
    for needed in ["<WHAT>", "--why", "--clone"] {
        assert!(bare.err.contains(needed), "{needed}: {}", bare.err);
    }
    assert!(!bare.err.contains("--done"), "{}", bare.err);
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
