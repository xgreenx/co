//! What a value is made of.

use super::{
    Says::{
        Holds,
        Not,
        Open,
    },
    says,
    told,
    why,
};

#[test]
fn every_caller_gives_a_function_what_another_one_answers() {
    assert_eq!(
        says(
            "find call of Store::write\nwhere not in library::*\nwhere not in untold::*\n\
             must arg path from call of Home::path"
        ),
        told([
            ("from_path", Holds),
            ("from_fixed", Not),
            ("from_one_of_two", Not),
            ("from_path_or_fixed", Not),
            ("from_last_write", Holds),
            ("from_loop", Holds),
            ("given", Holds),
            ("given_wrongly", Not),
            ("from_nobody", Open),
            ("from_first_argument", Not),
            ("in_closure", Holds),
            ("in_loop_closure", Open),
            ("from_cell", Open),
            ("always", Holds),
            ("never", Not),
            ("sometimes", Not),
            ("land", Not),
            ("each", Open),
            ("sixth", Holds),
            ("again", Holds),
            ("from_left", Not),
            ("from_same", Holds),
            ("from_chosen", Open),
            ("from_borrowed", Holds),
            ("write_to", Open),
            ("from_trimmed", Holds),
            ("from_replaced", Open),
            ("from_made", Open),
            ("from_inside", Open),
            ("first_or_second", Open),
            ("second_or_first", Open),
            ("out_of_a_call", Open),
            ("of_another", Holds),
            ("replaced", Open),
            ("set_by_a_function", Open),
            ("set_by_a_closure", Open),
            ("set_in_a_struct", Open),
            ("set_by_who_is_given_it", Open),
            ("set_by_a_pointer", Not),
            ("set_before", Holds),
            ("another_element", Open),
            ("one_of_two_elements", Open),
            ("each_element", Holds),
            ("from_a_file", Open),
            ("with_an_ending", Open),
            ("emptied", Open),
            ("first_removed", Open),
            ("resized", Open),
            ("last_removed", Open),
            ("taken_out", Open),
            ("or_fixed", Open),
            ("or_path", Holds),
            ("mapped_or_fixed", Open),
            ("or_empty", Open),
            ("and_fixed", Open),
            ("first_of_two", Open),
            ("first_before_pushed", Open),
            ("pushed", Holds),
            ("of_a_key", Open),
            ("by_an_index", Open),
            ("of_a_chain", Open),
            ("front", Open),
            ("greatest", Open),
            ("by_a_pattern", Open),
            ("of_an_entry", Open),
            ("by_a_function", Open),
            ("by_another_function", Open),
            ("by_a_function_of_one", Holds),
            ("of_a_pair", Not),
            ("of_an_unwrapped_pair", Not),
            ("by_a_closure", Open),
            ("by_a_function_as_closure", Open),
            ("by_a_closure_of_each", Open),
            ("by_an_index_in_a_closure", Open),
            ("by_a_closure_of_one", Holds),
            ("by_a_pointer", Not),
            ("by_a_given_pointer", Open),
            ("by_a_given_closure", Open),
            ("by_a_lent_closure", Open),
            ("by_a_boxed_closure", Open),
            ("by_one_of_two", Open),
            ("by_a_made_closure", Open),
            ("by_a_field", Open),
            ("or_by_a_pointer", Open),
            ("by_a_call_of_a_pointer", Open),
            ("by_a_trait", Open),
            ("by_the_greatest", Open),
            ("by_a_trim", Holds),
            ("by_a_source", Holds),
            ("by_a_closure_alone", Not),
            ("asked_by_a_closure", Not),
            ("of_an_end", Open),
            ("drained", Open),
            ("sorted", Open),
            ("from_a_lazy_static", Open),
            ("behind_a_question_mark", Holds),
            ("of_an_error", Open),
            ("beside_an_error", Not),
            ("from_a_future", Not),
            ("from_a_future_that_may_fail", Holds),
            ("from_a_list", Holds),
            ("from_a_fixed_list", Not),
            ("set_by_a_list", Open),
            ("from_a_link", Open),
            ("from_text", Open),
            ("from_format", Open),
            ("from_conversion", Open),
            ("from_a_macro", Open),
            ("from_plain", Holds),
            ("from_str", Open),
            ("from_wrapped", Open),
            ("from_held", Not),
            ("from_a_variant", Not),
            ("from_a_given_variant", Holds),
        ])
    );
}

#[test]
fn a_value_may_come_from_another_source_on_each_way() {
    assert_eq!(
        says(
            "find call of Store::write\n\
             where in from_one_of_two or in from_path_or_fixed\n\
             must arg path from call of Home::path or arg path from call of other_path"
        ),
        told([
            ("from_one_of_two", Holds),
            ("from_path_or_fixed", Not),
            // It is run in there.
            ("in_closure", Holds),
        ])
    );
}

/// A value that comes from there on one of two ways is no value that does not come from there.
#[test]
fn not_from_means_on_no_way() {
    assert_eq!(
        says("find make of Record\nmust not arg word from read of Question.what"),
        told([
            ("from_what", Not),
            ("from_either", Not),
            ("from_neither", Holds)
        ])
    );
}

#[test]
fn an_argument_is_named_by_its_number_too() {
    assert_eq!(
        says(
            "find make of Record\nwhere in from_what\nmust arg 2 from read of Question.what"
        ),
        told([("from_what", Holds)])
    );
}

#[test]
fn a_place_that_gives_it_otherwise_is_named() {
    assert_eq!(
        why("find call of Store::write\nwhere in given_wrongly\n\
             must arg path from call of Home::path"),
        "path is given to writes::given_wrongly at cases.rs:95, it is the fixed value \"/tmp\""
    );
}

#[test]
fn a_field_that_one_place_sets_otherwise_names_it() {
    assert_eq!(
        why("find call of Store::write\nwhere in sometimes\n\
             must arg path from call of Home::path"),
        "Sometimes::path is set at cases.rs:172, it is the fixed value \"/tmp\""
    );
}

/// What an object holds beside is no part of what one of its functions answers.
#[test]
fn an_answer_holds_what_flows_into_it_alone() {
    assert_eq!(
        says(
            "find call of Store::write\nwhere in from_left\n\
              must not arg path from call of Home::path"
        ),
        told([("from_left", Holds)])
    );
}

/// A constructor that is handed on makes the type with what it is given there, and a constant makes one too.
#[test]
fn what_a_handed_on_constructor_and_a_constant_make_counts() {
    let made = |of: &str| {
        says(&format!(
            "find make of {of}\nmust arg 1 from call of Home::path"
        ))
    };
    assert_eq!(
        made("Wrapped"),
        told([("wraps", Holds), ("hands_on", Open)])
    );
    assert_eq!(
        made("Held"),
        told([("HELD", Not), ("STILL", Not), ("holds", Holds)])
    );
}

#[test]
fn a_field_of_a_variant_is_named() {
    assert_eq!(
        says(
            "find make of Event::Sent\nwhere not in Event::clone\n\
             must arg to from call of Home::path"
        ),
        told([("to_home", Holds), ("by_home", Not)])
    );
}
