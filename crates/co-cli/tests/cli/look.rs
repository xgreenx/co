//! `co look`: what a member says of a row whose work is merged.

use crate::company::{
    Desk,
    is_action,
};

/// Breaks: hide who has to mend the row; free one that is not done; or let another member than its builder say so in vain.
#[test]
fn a_done_row_that_does_not_work_is_free_again() {
    let desk = Desk::new();
    desk.hired("dev-9");
    let plan = |state: &str| {
        desk.plans(&format!(
            "| row | owner | state |\n|---|---|---|\n\
             | Menu | dry-developer (took; was free (developer)) | {state} |\n"
        ));
    };
    plan("open");
    desk.takes("Menu");
    desk.merged("https://github.com/acme/site/pull/7", "Menu");
    let fails = || {
        let said = ["look", "fails", desk.task(), "Menu", "it lists nothing"];
        desk.runs("dev-9", &said)
    };
    let refused = fails().expect_err("a refusal").to_string();
    assert!(refused.contains("is not done yet"), "{refused}");
    plan("done");
    let noted = fails().expect("the row is free");
    assert!(noted.contains("is open again"), "{noted}");
    let plan = desk.plan();
    assert!(
        plan.contains("| Menu | free (developer) | open |"),
        "{plan}"
    );
}

/// Break: go on naming a look to anybody: a list of them, or a word that takes or ends one.
#[test]
fn nobody_takes_a_look() {
    for words in [
        &["look"][..],
        &["look", "take", "T-0001", "Menu"],
        &["look", "works", "T-0001", "Menu", "it lists both"],
        &["look", "waits", "T-0001", "Menu", "a guest"],
        &["look", "again", "T-0001", "Menu"],
    ] {
        assert!(!is_action(words), "{words:?}");
    }
}

/// Breaks: end the row without a word to the member it was meant for; or end it for a call that names none.
#[test]
fn a_row_that_another_one_built_ends_by_a_command_and_who_it_was_for_hears() {
    let desk = Desk::new();
    desk.hired("dev-9");
    desk.plans(
        "| row | owner | after | state |\n|---|---|---|---|\n\
         | Menu | dry-developer (took; was free (developer)) | | open |\n\
         | Door | only dev-9 | Menu | open |\n",
    );
    desk.takes("Menu");
    desk.merged("https://github.com/acme/site/pull/7", "Menu");
    let built = |rest: &[&str]| {
        desk.runs(
            "developer",
            &[&["look", "built", desk.task(), "Menu"], rest].concat(),
        )
    };
    let door = format!("{}/Door", desk.task());
    let said = built(&[&door]).expect("the end of the row");
    assert!(said.contains("row Door is done"), "{said}");
    let untold = format!("dev-9 was not told that {door} is over");
    assert!(said.contains(&untold), "{said}");
    let plan = desk.plan();
    assert!(
        plan.contains("| Door | only dev-9 | Menu | done |"),
        "{plan}"
    );
}
