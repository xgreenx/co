//! How a value stands to a limit, and where the language itself may end the program, over the facts of `limits.rs`.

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
    written_in,
};
use co_intents::{
    Answer,
    Check,
    CrateFacts,
    Program,
    Remark,
};
use std::{
    fs,
    path::Path,
    sync::LazyLock,
};
use tempfile::TempDir;

static LIMITS: LazyLock<Vec<u8>> = LazyLock::new(|| written("limits", "lib"));

fn run(lines: &str) -> Answer {
    run_over(&LIMITS, lines)
}

fn run_over(limits: &[u8], lines: &str) -> Answer {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("limits.flow"), limits).expect("the facts");
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let checks = Check::read(&format!("check it\n{lines}")).expect("a check");
    checks[0].run(&Program::new(&facts)).expect("an answer")
}

fn says(lines: &str) -> Vec<(String, Says)> {
    says_of(run(lines))
}

/// What is said of each call of `take` in the functions of one module.
fn taken(module: &str, asks: &str) -> Vec<(String, Says)> {
    let answer = run(&format!("find call of take\nmust arg length {asks}"));
    let places = answer.places.into_iter();
    let places = places
        .filter(|place| place.function.starts_with(module))
        .collect();
    says_of(Answer { places, ..answer })
}

#[test]
fn a_value_is_within_its_limit() {
    for (function, says) in taken("bounded", "at most const MOST") {
        assert_eq!(says, Holds, "{function}");
    }
}

#[test]
fn a_value_that_nothing_bounds_is_told() {
    for (function, says) in taken("unbounded", "at most const MOST") {
        assert_eq!(says, Not, "{function}");
    }
}

#[test]
fn what_no_rule_proves_is_not_known() {
    for (function, says) in taken("untold", "at most const MOST") {
        assert_eq!(says, Open, "{function}");
    }
}

#[test]
fn all_places_are_asked() {
    let count = |module: &str| taken(module, "compared").len();
    assert_eq!(["bounded", "unbounded", "untold"].map(count), [22, 12, 31]);
}

/// A limit that may be reached is not below it, and a lower one is asked for by other words.
#[test]
fn each_side_is_told_from_the_others() {
    let of = |function: &str, asks: &str| {
        let check = format!("find call of take\nwhere in {function}\nmust arg 1 {asks}");
        says(&check)
    };
    assert_eq!(of("by_if", "less than const MOST"), told([("by_if", Not)]));
    assert_eq!(
        of("by_two", "less than const MOST"),
        told([("by_two", Holds)])
    );
    assert_eq!(
        of("the_wrong_side", "more than const MOST"),
        told([("the_wrong_side", Holds)])
    );
    assert_eq!(
        of("by_clamp", "at least const LEAST"),
        told([("by_clamp", Holds)])
    );
    assert_eq!(
        of("by_min", "at least const LEAST"),
        told([("by_min", Not)])
    );
    assert_eq!(
        of("field_itself", "at most read of Limits.most"),
        told([("field_itself", Holds)])
    );
    assert_eq!(
        of(
            "field_itself",
            "at most call of limit or read of Limits.most"
        ),
        told([("field_itself", Holds)])
    );
    assert_eq!(
        of("field_itself", "less than read of Limits.most"),
        told([("field_itself", Not)])
    );
    assert_eq!(
        of("by_range", "less than const MOST"),
        told([("by_range", Holds)])
    );
    assert_eq!(
        of("by_range_with_its_end", "less than const MOST"),
        told([("by_range_with_its_end", Open)])
    );
    assert_eq!(
        of("by_something_else", "at most read of Limits.most"),
        told([("by_something_else", Holds)])
    );
    assert_eq!(
        of("by_something_else", "less than a fixed value"),
        told([("by_something_else", Open)])
    );
    // What the constant comes to is not in the facts, its name is.
    assert_eq!(
        of("by_if", "at most const WORKED_OUT"),
        told([("by_if", Open)])
    );
}

#[test]
fn a_look_is_told_from_none() {
    let of = |function: &str| {
        says(&format!(
            "find call of take\nwhere in {function}\nmust arg length compared"
        ))
    };
    for (function, says) in [
        ("by_if", Holds),
        ("by_field", Holds),
        ("by_result", Holds),
        ("by_something_else", Holds),
        ("the_wrong_side", Holds),
        ("by_fixed", Holds),
        ("by_sum", Open),
        ("by_function", Open),
        ("kept", Holds),
        ("changed_since", Open),
        ("never", Not),
        ("behind_it", Not),
        ("on_one_way", Not),
        ("read", Not),
        ("counted", Not),
        ("by_remainder", Not),
        ("half_of_the_smaller", Open),
        ("by_range", Open),
        ("another_element", Open),
        ("by_our_conversion", Open),
        ("copied_then_compared", Holds),
        ("by_what_is_left", Open),
    ] {
        assert_eq!(of(function), told([(function, says)]));
    }
}

#[test]
fn values_that_are_no_plain_numbers_are_compared() {
    let small = "find call of take_small\nmust arg length compared";
    assert_eq!(says(small), told([("small", Open)]));
    // A letter is cut by a type of one byte, and is the same in one of four.
    assert_eq!(
        says("find call of take_letter\nmust arg letter compared"),
        told([("letter_cut", Open), ("letter_whole", Holds)])
    );
    assert_eq!(
        says("find call of take_text\nmust arg text at most const LONG_TOO"),
        told([("text_that_begins_alike", Open)])
    );
    assert_eq!(
        says("find call of take_head\nmust arg head compared"),
        told([("head_by_kind", Open), ("head_unseen", Not)])
    );
    assert_eq!(
        says("find call of wait\nmust arg time compared"),
        told([
            ("short_wait", Holds),
            ("limited_wait", Holds),
            ("long_wait", Not)
        ])
    );
    assert_eq!(
        says("find call of wait\nmust arg time at most const LONGEST"),
        told([
            ("short_wait", Open),
            ("limited_wait", Open),
            ("long_wait", Not)
        ])
    );
    // A float that is no number is neither more nor less.
    assert_eq!(
        says("find call of weigh\nmust arg weight at most a fixed value"),
        told([("weight_by_no", Open), ("weight_by_yes", Holds)])
    );
}

/// What the code alone shows to fit is no place.
#[test]
fn the_places_that_may_crash_are_found() {
    let of = |kind: &str| -> Vec<String> {
        let all = says(&format!("find crash of {kind}\nmust not in limit"));
        all.into_iter().map(|(function, _)| function).collect()
    };
    assert_eq!(
        of("index"),
        [
            "by_copy_of_an_element",
            "looks_up",
            "another_element",
            "another_element",
            "the_next_element",
            "the_next_element",
            "field_of_another",
            "field_of_another",
            "index_of_array",
            "index_of_slice",
            "fixed_in_slice",
            "index_of_vec",
            "index_of_loop",
            "index_of_range",
            "index_past_range",
            "index_of_remainder",
            "set_in_vec",
            "key_of_map",
            "part",
        ]
    );
    assert_eq!(of("slice"), ["slice_of_text", "rest_of"]);
    assert_eq!(
        of("division"),
        [
            "index_of_remainder",
            "divides",
            "divides_looked_at",
            "divides_borrowed",
            "divides_time"
        ]
    );
    assert_eq!(
        of("overflow"),
        [
            "from",
            "by_count",
            "changed_in_a_loop",
            "change",
            "by_sum",
            "counted",
            "the_next_element",
            "index_of_loop",
            "halves",
            "adds",
            "adds_borrowed",
            "last_of",
            "last_of_a_type",
            "shifted_by",
            "turns",
            "part"
        ]
    );
}

/// Break: tell a sum of a borrowed number as a crash where the build lets it go on.
#[test]
fn nothing_overflows_where_the_build_does_not_look() {
    let here = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/intents");
    let limits = written_in(
        Path::new(here),
        "limits",
        "lib",
        &["-C", "overflow-checks=off"],
    );
    let of = |kind: &str| {
        let lines = format!("find crash of {kind}\nmust not in limit");
        says_of(run_over(&limits, &lines))
    };
    assert_eq!(of("overflow"), told([]));
    assert!(of("division").contains(&("divides_borrowed".to_owned(), Holds)));
}

#[test]
fn a_crash_is_asked_by_who_reaches_it_and_by_its_values() {
    assert_eq!(
        says("find crash of division\nmust not in divides"),
        told([
            ("index_of_remainder", Holds),
            ("divides", Not),
            ("divides_looked_at", Holds),
            ("divides_borrowed", Holds),
            ("divides_time", Holds)
        ])
    );
    assert_eq!(
        says("find crash of division\nmust arg divisor compared"),
        told([
            ("index_of_remainder", Not),
            ("divides", Not),
            ("divides_looked_at", Holds),
            ("divides_borrowed", Open),
            ("divides_time", Not)
        ])
    );
    // The length decides of a fixed index.
    assert_eq!(
        says(
            "find crash of index\nwhere in index_of_slice or in fixed_in_slice\nmust arg index compared"
        ),
        told([("index_of_slice", Holds), ("fixed_in_slice", Open)])
    );
    assert_eq!(
        says(
            "find crash of index\nwhere in index_of_loop\n\
             must arg index less than call of len"
        ),
        told([("index_of_loop", Holds)])
    );
    assert_eq!(
        says(
            "find crash of index\nwhere in index_of_range or in index_past_range or in index_of_remainder\n\
             must arg index less than call of len"
        ),
        told([
            ("index_of_range", Holds),
            ("index_past_range", Open),
            ("index_of_remainder", Open)
        ])
    );
    assert_eq!(
        says("find crash of slice\nmust arg range compared"),
        told([("slice_of_text", Not), ("rest_of", Open)])
    );
}

#[test]
fn an_answer_says_what_its_words_leave_open() {
    let crash = run("find crash\nmust not in limit");
    assert_eq!(crash.remarks, [Remark::Crashes, Remark::Wraps]);
    let limit = run("find call of take\nmust arg length compared");
    assert_eq!(limit.remarks, [Remark::Limit]);
}

/// The opposite of a `bool` is told from what is worked out otherwise.
#[test]
fn a_case_is_followed_through_its_opposite() {
    let after = |function: &str, case: &str| {
        says(&format!(
            "find call of Db::act\nwhere in {function}\nmust after call of Db::done gave {case}"
        ))
    };
    assert_eq!(after("turned_case", "true"), told([("turned_case", Holds)]));
    assert_eq!(
        after("turned_and_kept", "false"),
        told([("turned_and_kept", Holds)])
    );
    assert_eq!(
        after("turned_and_kept", "true"),
        told([("turned_and_kept", Not)])
    );
    for function in ["answers_turned", "answers_compared"] {
        assert_eq!(
            says(&format!("find way out of {function}\nmust not an error")),
            told([(function, Holds)])
        );
    }
}
