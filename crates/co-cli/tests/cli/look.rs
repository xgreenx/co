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

/// Breaks: take the look without the numbers of the parts; end it while one has no word; or drop what `--seen` says.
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

    let refused = look("works", &["it works", "--seen", "1=it opened"]);
    let refused = refused.expect_err("a refusal").to_string();
    assert!(
        refused.contains(":\n2. It lists both dishes.\n"),
        "{refused}"
    );
    let parts = ["it works", "--seen", "1=it opened", "--seen", "2=both show"];
    let noted = look("works", &parts).expect("the end of the look");
    assert!(noted.contains("row Menu of"), "{noted}");
    assert!(look("works", &parts).is_err(), "the look is over");
}
