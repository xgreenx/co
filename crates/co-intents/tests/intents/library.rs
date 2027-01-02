//! The functions of the language that have a rule, each by a right and by a wrong value.

use super::{
    Says::{
        Holds,
        Not,
        Open,
    },
    says,
    told,
};

/// Each rule has a case where the path is written, and one where something else is and a yes would be wrong. The last
/// functions have no rule.
#[test]
fn each_function_with_a_rule_answers_rightly() {
    assert_eq!(
        says(
            "find call of Store::write\nwhere in library::*\n\
             must arg path from call of Home::path"
        ),
        told([
            ("awaited", Holds),
            ("awaited_otherwise", Not),
            ("asked", Holds),
            ("asked_otherwise", Not),
            ("asked_of_some", Holds),
            ("asked_of_some_otherwise", Not),
            ("push_str", Open),
            ("push_str_otherwise", Not),
            ("push", Holds),
            ("push_otherwise", Open),
            ("next", Holds),
            ("next_otherwise", Open),
            ("as_ref", Holds),
            ("as_ref_otherwise", Not),
            ("clone", Holds),
            ("clone_otherwise", Not),
            ("deref", Holds),
            ("deref_otherwise", Not),
            ("to_owned", Holds),
            ("to_owned_otherwise", Not),
            ("to_string", Holds),
            ("to_string_otherwise", Not),
            ("as_str", Holds),
            ("as_str_otherwise", Not),
            ("string_from", Holds),
            ("string_from_otherwise", Not),
            ("path_from", Open),
            ("path_from_otherwise", Not),
            ("format", Open),
            ("format_otherwise", Not),
            ("join", Open),
            ("join_otherwise", Not),
            ("of_a_list", Holds),
            ("of_a_list_otherwise", Open),
            ("leak", Holds),
            ("leak_otherwise", Not),
            ("iter", Holds),
            ("iter_otherwise", Open),
            ("collect", Holds),
            ("collect_otherwise", Open),
            ("trim", Holds),
            ("trim_otherwise", Not),
            ("into", Holds),
            ("into_otherwise", Not),
            ("first", Holds),
            ("first_otherwise", Open),
            ("map_each", Holds),
            ("map_each_otherwise", Not),
            ("and_then", Holds),
            ("and_then_otherwise", Not),
            ("map", Holds),
            ("map_otherwise", Not),
            ("map_result", Holds),
            ("map_result_otherwise", Open),
            ("filter", Holds),
            ("filter_otherwise", Not),
            ("filter_each", Holds),
            ("filter_each_otherwise", Open),
            ("expect", Holds),
            ("expect_otherwise", Not),
            ("unwrap", Holds),
            ("unwrap_otherwise", Not),
            ("ok_or", Holds),
            ("ok_or_otherwise", Not),
            ("ok_or_else", Holds),
            ("ok_or_else_otherwise", Open),
            ("unwrap_or", Holds),
            ("unwrap_or_otherwise", Open),
            ("unwrap_or_else", Holds),
            ("unwrap_or_else_otherwise", Open),
            ("as_deref", Holds),
            ("as_deref_otherwise", Not),
            ("as_option_ref", Holds),
            ("as_option_ref_otherwise", Not),
            ("map_err", Holds),
            ("map_err_otherwise", Open),
            ("ok", Holds),
            ("ok_otherwise", Not),
            ("expect_ok", Holds),
            ("expect_ok_otherwise", Not),
            ("unwrap_ok", Holds),
            ("unwrap_ok_otherwise", Not),
            ("unwrap_ok_or", Holds),
            ("unwrap_ok_or_otherwise", Open),
            ("unwrap_ok_or_else", Holds),
            ("unwrap_ok_or_else_otherwise", Open),
            ("begun", Holds),
            ("begun_otherwise", Not),
            ("begun_list", Holds),
            ("begun_list_otherwise", Not),
            ("or_else_untold", Open),
            ("or_else_untold_otherwise", Open),
            ("counted", Open),
            ("counted_otherwise", Open),
            ("pushed_path", Open),
            ("pushed_path_otherwise", Open),
            ("emptied", Open),
            ("emptied_otherwise", Open),
        ])
    );
}

/// What puts a fixed piece beside the path answers of both: the path is in it, and it is not from there alone.
#[test]
fn what_lies_beside_something_else_is_still_from_there() {
    let says = |function: &str| {
        says(&format!(
            "find call of Store::write\nwhere in library::{function}\n\
             must not arg path from call of Home::path"
        ))
    };
    for function in ["push_str", "format", "join"] {
        assert_eq!(says(function), told([(function, Not)]));
        let other = format!("{function}_otherwise");
        assert_eq!(says(&other), told([(other.as_str(), Holds)]));
    }
}
