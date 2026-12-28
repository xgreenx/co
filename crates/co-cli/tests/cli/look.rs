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

/// Breaks: take a part without a number, or keep the command from whoever doubts a done row.
#[test]
fn a_part_is_named_by_its_number_and_a_done_row_alone_is_looked_at_again() {
    let desk = Desk::new();
    let task = desk.task();
    let refused = |args: &[&str]| {
        let ran = desk.runs("dev-1", args);
        ran.expect_err("a refusal").to_string()
    };
    let works = [
        "look", "works", task, "Menu", "it opens", "--seen", "0=a bell",
    ];
    let named = refused(&works);
    assert!(named.contains("`1,3-5=<what it showed>`"), "{named}");
    let again = refused(&["look", "again", task, "Menu"]);
    assert!(again.contains("Menu"), "{again}");
}
