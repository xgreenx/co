//! Loops that come to a place on each round, and loops that may not, over `cases::rounds`.

use super::{
    Says::{
        self,
        Holds,
        Not,
        Open,
    },
    says,
    told,
    why,
};

/// What the places of these functions say of `must not in a loop` and of `must in a loop`.
fn loops<const N: usize>(of: [(&str, Says, Says); N]) {
    for (function, not, within) in of {
        for (line, truth) in [("not in", not), ("in", within)] {
            assert_eq!(
                says(&format!(
                    "find call of rounds::acts\nwhere in rounds::{function}\nmust {line} a loop"
                )),
                told([(function, truth)]),
                "{function}: {line}"
            );
        }
    }
}

/// A loop comes to a function, and a branch in there decides whether it goes on to the place: a case of what the function is
/// given, a failure on the way, and a refusal two calls below the loop.
#[test]
fn a_loop_behind_a_branch_is_not_known() {
    loops([
        ("by_case", Open, Open),
        ("after_a_failure", Open, Open),
        ("after_a_refusal", Open, Open),
    ]);
}

/// The same where the branch stands in the loop, and where the language may not run the closure that calls.
#[test]
fn a_round_that_may_skip_the_call_is_not_known() {
    loops([("skipped", Open, Open), ("made_once", Open, Open)]);
}

#[test]
fn a_loop_around_the_place_itself_is_one() {
    loops([
        ("around_itself", Not, Holds),
        ("around_its_closure", Not, Holds),
    ]);
}

/// What leaves the loop or ends the program is no round without the place.
#[test]
fn a_loop_that_always_comes_to_the_place_is_one() {
    loops([
        ("always", Not, Holds),
        ("or_ends", Not, Holds),
        ("by_a_closure", Not, Holds),
        ("by_an_iterator", Not, Holds),
        ("inner", Not, Holds),
        ("behind_a_loop", Not, Holds),
        ("until_a_failure", Not, Holds),
    ]);
}

/// A failure on the way to the place ends the loop, through a function that hands it on, by an `expect` or behind an `.await`.
#[test]
fn a_failure_that_ends_the_loop_is_no_round() {
    loops([
        ("ends_by_failure", Not, Holds),
        ("must_be_good", Not, Holds),
        ("waited_for", Not, Holds),
    ]);
}

/// The loop, or a function on the way, goes on all the same; so may a list that runs a closure.
#[test]
fn a_failure_that_is_passed_over_is_a_round() {
    loops([
        ("told_and_passed_over", Open, Open),
        ("inside_of_one_that_logs", Open, Open),
        ("waited_and_passed_over", Open, Open),
        ("by_a_list", Open, Open),
    ]);
}

/// A way that answers well without the place counts, whatever comes of a failure; the branch that is named is that one.
#[test]
fn a_good_answer_without_the_place_is_a_round() {
    loops([("done_or_failed", Open, Open)]);
    let why = why_not("done_or_failed");
    let at = line("fn done_or_failed(ask: &Ask) -> Result<(), ()> {") + 2;
    assert!(
        why.contains(&format!("the branch at cases.rs:{at}")),
        "{why}"
    );
}

/// One loop that always comes there settles it beside one that may not.
#[test]
fn a_certain_loop_decides_beside_another() {
    loops([("by_one", Not, Open)]);
}

#[test]
fn a_branch_without_a_loop_is_none() {
    loops([("by_none", Holds, Not)]);
}

/// Why the place in this function is not known to stand in no loop.
fn why_not(function: &str) -> String {
    why(&format!(
        "find call of rounds::acts\nwhere in rounds::{function}\nmust not in a loop"
    ))
}

/// The line of `cases.rs` that reads so, from 1.
fn line(text: &str) -> usize {
    let mut lines = include_str!("cases.rs").lines();
    let line = lines.position(|line| line.trim() == text);
    line.expect("the line") + 1
}

#[test]
fn a_loop_that_may_not_come_there_names_its_branch() {
    for (function, repeats, by) in [
        (
            "by_case",
            line("by_case(&ask);"),
            format!(
                "the branch at cases.rs:{}",
                line("fn by_case(ask: &Ask) {") + 1
            ),
        ),
        (
            "inside_of_one_that_logs",
            line("logs();"),
            format!(
                "the branch at cases.rs:{}",
                line("fn inside_of_one_that_logs() -> Result<(), ()> {") + 1
            ),
        ),
        (
            "made_once",
            line("kept.get_or_init(|| made_once());"),
            format!(
                "the call at cases.rs:{}, which may not run its closure",
                line("kept.get_or_init(|| made_once());")
            ),
        ),
    ] {
        assert_eq!(
            why_not(function),
            format!(
                "it repeats at cases.rs:{repeats}, and whether it comes to the place from there hangs on {by}"
            )
        );
    }
}
