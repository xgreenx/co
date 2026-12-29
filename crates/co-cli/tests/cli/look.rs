//! `co look`: what a member has to say of a look.

use crate::company::Desk;

/// Breaks: note a look that waits for something nobody can tell the time of; or refuse it without the command to give.
#[test]
fn a_look_that_waits_says_when_it_can_be_seen() {
    let desk = Desk::new();
    let task = desk.task();
    let refused = desk
        .runs("dev-1", &["look", "waits", task, "Menu", "a guest"])
        .expect_err("a refusal")
        .to_string();
    for flag in ["--at <time>`", "--event \"<what has to happen>\"`"] {
        assert!(refused.contains(flag), "{refused}");
    }
    let command = format!("`co look waits {task} Menu \"<for what>\"");
    assert!(refused.contains(&command), "{refused}");
}

/// Breaks: look once more at an open row, whose last merge opens its look; or refuse a done one.
#[test]
fn a_done_row_alone_is_looked_at_again() {
    let desk = Desk::new();
    let plan = |state: &str| {
        desk.plans(&format!(
            "| row | owner | state |\n|---|---|---|\n| Menu | dry-developer | {state} |\n"
        ));
    };
    desk.merged("https://github.com/acme/site/pull/7", "Menu");
    let again = || desk.runs("dev-1", &["look", "again", desk.task(), "Menu"]);
    plan("open");
    let refused = again().expect_err("a refusal").to_string();
    assert!(refused.contains("is open"), "{refused}");
    plan("done");
    let noted = again().expect("a look");
    assert!(noted.contains("once more whether row Menu"), "{noted}");
}

/// Breaks: take the look without the numbers of the parts; refuse its end while one has no word; or drop what
/// `--seen` says.
#[test]
fn a_look_is_taken_and_ended_by_the_parts_of_its_row() {
    let desk = Desk::new();
    desk.hired("dev-9");
    desk.plans(
        "| row | owner | state |\n|---|---|---|\n\
         | Menu opens. It lists both dishes. | dry-developer | done |\n",
    );
    desk.merged("https://github.com/acme/site/pull/7", "Menu");
    let look = |does: &str, rest: &[&str]| {
        desk.runs(
            "dev-9",
            &[&["look", does, desk.task(), "Menu"], rest].concat(),
        )
    };
    look("again", &[]).expect("a look");
    let taken = look("take", &[]).expect("the look");
    assert!(taken.contains("\n2. It lists both dishes.\n"), "{taken}");

    let parts = ["it works", "--seen", "1=it opened"];
    let noted = look("works", &parts).expect("the end of the look");
    assert!(noted.contains("row Menu of"), "{noted}");
    assert!(look("works", &parts).is_err(), "the look is over");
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
    assert!(said.contains("dev-9"), "{said}");
    let plan = desk.plan();
    assert!(
        plan.contains("| Door | only dev-9 | Menu | done |"),
        "{plan}"
    );
}
