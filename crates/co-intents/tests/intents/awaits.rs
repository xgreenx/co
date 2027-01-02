//! Checks over async code: what stands before an `.await` and behind it, and what a future does and answers.

use super::{
    Says::{
        self,
        Holds,
        Not,
        Open,
    },
    says_of,
    told,
    written,
};
use co_intents::{
    Answer,
    Check,
    CrateFacts,
    Program,
};
use std::{
    fs,
    sync::LazyLock,
};
use tempfile::TempDir;

/// The facts of `waits.rs`.
static WAITS: LazyLock<Vec<u8>> = LazyLock::new(|| written("waits", "lib"));

fn says(lines: &str) -> Vec<(String, Says)> {
    says_of(run(lines))
}

fn run(lines: &str) -> Answer {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("waits.flow"), &*WAITS).expect("the facts");
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let checks = Check::read(&format!("check it\n{lines}")).expect("a check");
    checks[0].run(&Program::new(&facts)).expect("an answer")
}

/// Asks `must` of the one call of `act` in each of these functions.
fn of_each<const N: usize>(must: &str, expected: [(&str, Says); N]) {
    let found = expected.map(|(function, _)| {
        says(&format!("find call of act\nwhere in {function}\n{must}"))
    });
    let found: Vec<_> = found.into_iter().flatten().collect();
    assert_eq!(found, told(expected), "{must}");
}

#[test]
fn a_step_counts_across_an_await() {
    of_each(
        "must after call of seen",
        [
            ("across", Holds),
            ("across_wrongly", Not),
            ("across_one_way", Not),
        ],
    );
    of_each(
        "must then call of seen",
        [("across", Not), ("across_wrongly", Holds)],
    );
    of_each(
        "must not after call of seen",
        [("across", Not), ("across_wrongly", Holds)],
    );
}

#[test]
fn a_step_counts_in_a_function_that_is_waited_for() {
    of_each(
        "must after call of seen",
        [
            ("inside", Holds),
            ("inside_deeper", Holds),
            ("inside_one_way", Not),
            ("inside_later", Not),
            ("kept_first", Holds),
            ("kept_too_long", Not),
            ("in_a_block", Holds),
            ("by_a_method", Holds),
        ],
    );
    of_each(
        "must then call of seen",
        [
            ("inside_later", Holds),
            ("kept_too_long", Holds),
            ("inside", Not),
        ],
    );
    of_each(
        "must after call of sees",
        [
            ("inside", Holds),
            ("inside_deeper", Holds),
            ("inside_later", Not),
            ("kept_too_long", Not),
            ("by_a_method", Holds),
        ],
    );
}

/// The steps before the `.await` of a function stand before what it does, those behind its call do not.
#[test]
fn a_way_leads_up_through_the_await() {
    of_each(
        "must after call of seen",
        [
            ("acts_behind", Holds),
            ("acts_before", Not),
            ("acts_for_two", Not),
            ("acts_late", Holds),
        ],
    );
    of_each(
        "must then call of seen",
        [("acts_before", Holds), ("acts_behind", Not)],
    );
}

/// Break: count a future as run where nobody waits for it, or where it runs beside another.
#[test]
fn a_future_that_is_not_followed_is_not_known() {
    for must in ["must after call of seen", "must not after call of seen"] {
        of_each(
            must,
            [
                ("not_waited", Open),
                ("handed_on", Open),
                ("beside", Open),
                ("asked_once", Open),
                ("of_either", Open),
                ("acts_somewhere", Open),
                ("asked_by_hand", Open),
                ("of_one_that_works", Open),
            ],
        );
    }
}

/// Which call made it is not told, but what each of them makes does the step for certain.
#[test]
fn a_future_that_one_of_two_calls_made_is_known_where_both_do_the_step() {
    of_each(
        "must after call of seen",
        [("of_two_alike", Holds), ("of_two_perhaps", Open)],
    );
}

/// A future may be dropped where it waits, and then does nothing more.
#[test]
fn an_answer_says_that_it_counts_on_the_end_of_an_await() {
    for (function, must, counts) in [
        ("across_wrongly", "then call of seen", false),
        ("inside_later", "then call of seen", true),
        ("across_late", "then call of seen", true),
        ("acts_before", "then call of seen", false),
        ("acts_by_a_trait", "then call of seen", true),
        ("across_late", "not then call of checked", false),
        ("across", "after call of seen", false),
    ] {
        let lines = format!("find call of act\nwhere in {function}\nmust {must}");
        let answer = run(&lines);
        assert_eq!(answer.counted(), (1, 0, 0), "{function} {must}");
        assert_eq!(answer.to_the_end, counts, "{function} {must}");
    }
}

#[test]
fn a_call_of_an_async_function_stands_where_it_is_waited_for() {
    let asked = |function: &str, must: &str| {
        says(&format!(
            "find call of {function}\nmust {must} call of seen"
        ))
    };
    assert_eq!(
        asked("acts_late", "after"),
        told([("makes_it_early", Holds)])
    );
    assert_eq!(
        asked("acts_before", "then"),
        told([("waits_then_sees", Holds)])
    );
    assert_eq!(asked("acts_somewhere", "then"), told([("starts_it", Open)]));
    assert_eq!(
        asked("acts_somewhere", "after"),
        told([("starts_it", Holds)])
    );
}

#[test]
fn the_case_of_an_answer_is_followed_through_an_await() {
    of_each(
        "must after call of lands gave Ok",
        [
            ("by_case", Holds),
            ("by_wrong_case", Not),
            ("by_no_case", Open),
        ],
    );
    of_each(
        "must after call of checked gave Ok",
        [
            ("by_case_inside", Holds),
            ("by_case_deeper", Holds),
            ("by_case_forgotten", Open),
            ("by_case", Not),
        ],
    );
}

#[test]
fn what_an_async_function_answers_is_followed() {
    of_each(
        "must arg path from call of Home::path",
        [
            ("answered", Holds),
            ("same_path", Holds),
            ("same_fixed", Not),
            ("same_late", Holds),
            ("same_by_hand", Open),
            ("given", Holds),
            ("given_wrongly", Not),
            ("block", Holds),
            ("block_gives", Holds),
        ],
    );
    of_each(
        "must arg path from call of same",
        [("same_path", Holds), ("same_late", Holds)],
    );
}

#[test]
fn a_question_mark_in_an_async_function_hands_a_failure_on() {
    assert_eq!(
        says(
            "find call of checked\nwhere in checks or in forgets\nmust result handed on"
        ),
        told([("checks", Holds), ("forgets", Not)])
    );
}

#[test]
fn the_ways_out_of_an_async_function_are_those_of_its_future() {
    assert_eq!(
        says("find way out of fails\nmust an error"),
        told([("fails", Holds), ("fails", Not)])
    );
    assert_eq!(
        says("find way out of fails_in_a_box\nmust an error"),
        told([("fails_in_a_box", Open)])
    );
}

#[test]
fn an_async_function_is_asked_about_as_a_whole() {
    for (function, says_it) in [("sees", Holds), ("sees_perhaps", Not)] {
        assert_eq!(
            says(&format!(
                "find fn waits::{function}\nmust then call of seen here"
            )),
            told([(function, says_it)])
        );
    }
}
