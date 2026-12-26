//! The messages a hook or a prompt carries to a session name the tasks its turns serve, as those an inbox read prints do.

use crate::fixture::{
    Company,
    Counts,
    Line,
    PR_9,
    carried,
    co,
};

/// A prompt that names no task.
const WOKEN: &str = "<task-notification>the wait finished</task-notification>";

/// The standing reviewer's input tokens on each of the three tasks and tied to none, after `lines`.
fn served(lines: &[Line]) -> [u64; 4] {
    let company = Company::new();
    company.running("s", "local_s", None);
    company.transcript("s").write(lines);
    let document = company.answer(&co());
    let untied = document
        .untied
        .get("local_s")
        .map_or(0, |tokens| tokens.input);
    [
        document.input("T-0001"),
        document.input("T-0002"),
        document.input("T-0003"),
        untied,
    ]
}

/// Break: read an inbox's prints alone, and each of the three turns goes on with what came before it.
#[test]
fn a_turn_serves_the_task_a_hook_s_message_names() {
    let review = carried("M-0008", &format!("Review this at abc1234.\n\n{PR_9}"));
    assert_eq!(
        served(&[
            Line::user(WOKEN, "12:00"),
            Line::added(&review, "12:00"),
            Line::assistant("s1", 1, vec![], "12:01"),
            Line::user(WOKEN, "12:10"),
            Line::assistant("s2", 2, vec![], "12:11"),
            Line::added(&carried("M-0009", "T-0002 first."), "12:12"),
            Line::assistant("s3", 4, vec![], "12:13"),
            Line::user(WOKEN, "12:20"),
            Line::assistant("s4", 8, vec![], "12:21"),
            Line::feedback(&carried("M-0010", "Then T-0001."), "12:22"),
            Line::assistant("s5", 16, vec![], "12:23"),
        ]),
        [8 + 16, 2 + 4, 1, 0]
    );
}

/// Break: let every message ask, and the turn at work leaves its task for a message that names nothing; let none that
/// names nothing ask, and the turn it woke goes on with that task.
#[test]
fn a_message_that_names_no_task_unties_the_turn_it_starts_and_no_turn_under_way() {
    let free = carried("M-0009", "Are you free?");
    assert_eq!(
        served(&[
            Line::user(&format!("Review {PR_9}"), "12:00"),
            Line::assistant("s1", 1, vec![], "12:01"),
            Line::user(WOKEN, "12:10"),
            Line::assistant("s2", 2, vec![], "12:11"),
            Line::added(&free, "12:12"),
            Line::assistant("s3", 4, vec![], "12:13"),
            Line::user(WOKEN, "12:20"),
            Line::added(&free, "12:20"),
            Line::assistant("s4", 8, vec![], "12:21"),
        ]),
        [0, 0, 1 + 2 + 4, 8]
    );
}

/// A message too long to carry stands as its header line and the command that prints it. Break: take a header line with
/// no quoted text for a message, and the turn it starts is nobody's.
#[test]
fn a_message_named_as_too_long_leaves_the_turn_on_its_task() {
    let named = format!(
        "{}\n(too long to carry: `co msg show M-0009` prints it)",
        carried("M-0009", "")
    );
    assert_eq!(
        served(&[
            Line::user(&format!("Review {PR_9}"), "12:00"),
            Line::assistant("s1", 1, vec![], "12:01"),
            Line::user(WOKEN, "12:10"),
            Line::added(&named, "12:10"),
            Line::assistant("s2", 2, vec![], "12:11"),
        ]),
        [0, 0, 1 + 2, 0]
    );
}
