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

/// Break: look once more at an open row, whose last merge opens its look.
#[test]
fn an_open_row_is_not_looked_at_again() {
    let desk = Desk::new();
    let refused = desk
        .runs("dev-1", &["look", "again", desk.task(), "A"])
        .expect_err("a refusal")
        .to_string();
    assert!(refused.contains("is open"), "{refused}");
}
