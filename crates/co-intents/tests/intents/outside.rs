//! Values that a function is given, as what others come from: `arg q of F`, and `each arg`.

use super::{
    Says::{
        self,
        Holds,
        Not,
        Open,
    },
    groups::{
        run,
        says,
    },
    told,
};
use co_intents::Truth;

/// What is said of the calls of `put` in this function, asked whether their path is not what `source` names.
fn not_from(function: &str, source: &str) -> Vec<(String, Says)> {
    says(
        "",
        &format!(
            "find call of Disk::put\nwhere in {function}\nmust not arg path from {source}"
        ),
    )
}

/// The reason at the one place that the check of these lines is about.
fn why(list: &str, lines: &str) -> String {
    let answer = run(list, lines).expect("an answer");
    let [place] = answer.places.as_slice() else {
        panic!("{} places", answer.places.len());
    };
    match &place.truth {
        Truth::Holds => String::new(),
        Truth::DoesNotHold(why)
        | Truth::HoldsUnless(why)
        | Truth::DoesNotHoldUnless(why)
        | Truth::NotKnown(why) => why.clone(),
    }
}

#[test]
fn an_argument_of_a_door_reaches_a_path() {
    let given = not_from("as_given", "arg q of as_given");
    assert_eq!(given, told([("as_given", Not)]));
    let helped = not_from("by_a_helper", "arg q of by_a_helper");
    assert_eq!(helped, told([("helper", Not)]));
    let own = not_from("of_its_own", "arg q of of_its_own");
    assert_eq!(own, told([("of_its_own", Holds)]));
    // Nobody says who calls the other one.
    let other = not_from("no_door", "arg q of as_given");
    assert_eq!(other, told([("no_door", Open)]));
}

#[test]
fn an_argument_is_named_by_its_number_too() {
    let second = not_from("as_given", "arg 2 of as_given");
    assert_eq!(second, told([("as_given", Not)]));
    let first = not_from("as_given", "arg 1 of as_given");
    assert_eq!(first, told([("as_given", Open)]));
}

#[test]
fn a_cleaned_argument_is_told_apart() {
    let lines = |function: &str| {
        format!(
            "find call of Disk::put\nwhere in {function}\nmust not arg path from arg q of {function} or arg path from call of scrubbed"
        )
    };
    assert_eq!(says("", &lines("cleaned")), told([("cleaned", Holds)]));
    assert_eq!(says("", &lines("as_given")), told([("as_given", Not)]));
}

#[test]
fn a_field_of_an_argument_is_from_it() {
    let field = not_from("of_a_field", "arg p of of_a_field");
    assert_eq!(field, told([("of_a_field", Not)]));
    let waits = not_from("waits", "arg p of waits");
    assert_eq!(waits, told([("waits", Not)]));
    let disk = not_from("of_the_disk", "arg q of of_the_disk");
    assert_eq!(disk, told([("of_the_disk", Open)]));
}

#[test]
fn a_field_that_is_set_again_is_from_there() {
    let set = not_from("of_a_field_set_again", "arg p of of_a_field_set_again");
    assert_eq!(set, told([("of_a_field_set_again", Holds)]));
}

#[test]
fn what_keeps_an_argument_hands_it_on() {
    let kept = not_from("kept", "arg p of kept");
    assert_ne!(kept, told([("kept", Holds)]));
}

#[test]
fn each_argument_leaves_out_what_a_method_is_called_on() {
    let own = not_from("by_itself", "each arg of by_itself");
    assert_ne!(own, told([("by_itself", Not)]));
    let given = not_from("as_given", "each arg of as_given");
    assert_eq!(given, told([("as_given", Not)]));
}

/// A list as a repository has it.
const LIST: &str = "group door\ncall of as_given or call of of_a_field or call of as_a_whole\ncall of whole_cleaned or call of one_of_two or call of both_of_two\n\ngroup outside\neach arg of door";

#[test]
fn a_group_says_what_comes_from_outside() {
    let lines = |function: &str| {
        format!(
            "find call of Disk::put\nwhere in {function}\nmust not arg path from outside"
        )
    };
    assert_eq!(says(LIST, &lines("as_given")), told([("as_given", Not)]));
    assert_eq!(
        says(LIST, &lines("of_a_field")),
        told([("of_a_field", Not)])
    );
    assert_eq!(
        says(LIST, &lines("of_its_own")),
        told([("of_its_own", Holds)])
    );
}

#[test]
fn a_door_that_is_given_nothing_changes_nothing() {
    let list = LIST.replace("group door\n", "group door\ncall of given_nothing\n");
    let lines =
        "find call of Disk::put\nwhere in as_given\nmust not arg path from outside";
    assert_eq!(says(&list, lines), told([("as_given", Not)]));
    let alone = lines.replace("outside", "each arg of given_nothing");
    let refused = run("", &alone).expect_err("a refusal");
    assert!(
        refused.contains("`given_nothing` is given nothing"),
        "{refused}"
    );
}

#[test]
fn each_argument_of_a_place_is_asked_by_itself() {
    let lines = |function: &str| {
        format!(
            "find call of Disk::two\nwhere in {function}\nwhere each arg from outside\nmust each arg from call of scrubbed"
        )
    };
    assert_eq!(
        says(LIST, &lines("one_of_two")),
        told([("one_of_two", Not)])
    );
    assert_eq!(
        says(LIST, &lines("both_of_two")),
        told([("both_of_two", Holds)])
    );
    let why = why(LIST, &lines("one_of_two"));
    assert!(
        why.contains("arg other") && !why.contains("arg one"),
        "{why}"
    );
}

#[test]
fn each_field_of_an_argument_is_asked_by_itself() {
    let lines = |function: &str| {
        format!(
            "find call of Disk::store\nwhere in {function}\nmust not each arg from outside"
        )
    };
    assert_eq!(
        says(LIST, &lines("as_a_whole")),
        told([("as_a_whole", Not)])
    );
    let why = why(LIST, &lines("as_a_whole"));
    assert!(
        why.contains("arg params.path") && why.contains("arg params.count"),
        "{why}"
    );
}

#[test]
fn a_cleaned_field_is_right_and_one_as_given_is_wrong() {
    let lines = |function: &str| {
        format!(
            "find call of Disk::store\nwhere in {function}\nwhere each arg from outside\nmust each arg from call of scrubbed or each arg from a fixed value"
        )
    };
    let cleaned = says(LIST, &lines("whole_cleaned"));
    assert_eq!(cleaned, told([("whole_cleaned", Holds)]));
    assert_eq!(
        says(LIST, &lines("as_a_whole")),
        told([("as_a_whole", Not)])
    );
    let why = why(LIST, &lines("as_a_whole"));
    assert!(why.contains("arg params.path"), "{why}");
}

#[test]
fn a_value_from_outside_that_was_compared() {
    let lines = |function: &str| {
        format!(
            "find call of Disk::room\nwhere in {function}\nwhere each arg from each arg of {function}\nmust each arg compared"
        )
    };
    assert_eq!(says("", &lines("looked_at")), told([("looked_at", Holds)]));
    let given = says("", &lines("not_looked_at"));
    assert_eq!(given, told([("not_looked_at", Not)]));
}

#[test]
fn the_way_names_the_door_and_what_handed_it_on() {
    let why = why(
        "",
        "find call of Disk::put\nwhere in by_a_helper\nmust not arg path from arg q of by_a_helper",
    );
    assert!(
        why.contains("by_a_helper is given it as q") && why.contains("helper"),
        "{why}"
    );
}

#[test]
fn what_a_function_is_given_is_no_step() {
    let refused = |list: &str, lines: &str| run(list, lines).expect_err("a refusal");
    let found = refused(LIST, "find outside");
    assert!(
        found.contains("`outside` stands behind `from` alone"),
        "{found}"
    );
    let after = refused(LIST, "find call of Disk::put\nmust after outside");
    assert!(
        after.contains("`outside` stands behind `from` alone"),
        "{after}"
    );
    let limit = refused(
        "",
        "find call of Disk::put\nmust arg path at most arg q of as_given",
    );
    assert!(limit.contains("stands behind `from` alone"), "{limit}");
}

#[test]
fn an_argument_that_a_function_has_not_is_refused() {
    let refused = |source: &str| {
        let lines = format!("find call of Disk::put\nmust not arg path from {source}");
        run("", &lines).expect_err("a refusal")
    };
    let unknown = refused("arg wrong of as_given");
    assert!(
        unknown.contains("wrong") && unknown.contains("there are d, q"),
        "{unknown}"
    );
    assert!(refused("arg 9 of as_given").contains('9'));
    assert!(refused("arg q of not_there").contains("not_there"));
}

#[test]
fn a_value_that_may_be_from_there_is_not_known() {
    let lines = "find call of Disk::put\nwhere in by_itself\nmust not arg path from arg self of by_itself";
    assert_ne!(says("", lines), told([("by_itself", Holds)]));
    let whole = says(
        LIST,
        "find call of Disk::store\nwhere in as_a_whole\nmust not arg params from arg p of as_a_whole",
    );
    assert_eq!(whole, told([("as_a_whole", Not)]));
}

#[test]
fn a_type_is_asked_of_one_argument_alone() {
    let refused = run("", "find call of Disk::put\nmust each arg is str");
    let refused = refused.expect_err("a refusal");
    assert!(refused.contains("`is` asks of one argument"), "{refused}");
}
