//! Changes that no rule tells of leave neither a yes nor a no.

use super::{
    Says::{
        Holds,
        Not,
        Open,
    },
    says,
    told,
};

#[test]
fn what_is_changed_by_an_unknown_step_is_not_known() {
    for must in ["must", "must not"] {
        let check = format!(
            "find call of Store::write\nwhere in untold::*\n\
             {must} arg path from call of Home::path"
        );
        assert_eq!(
            says(&check),
            told([
                ("into_a_filled", Open),
                ("into_an_empty", Open),
                ("into_one_of_two", Open),
                ("by_first_mut", Open),
                ("by_iter_mut", Open),
                ("over_the_path", Open),
                ("put_in_and_cleared", Open),
                ("by_a_function_of_ours", Open),
                ("through_a_struct", Open),
                ("from_kept", Open),
                ("by_the_run_before", Open),
                ("by_a_closure_in_a_closure", Open),
                ("by_each_in_a_closure", Open),
                ("by_its_text", Open),
                ("text_of_any", Open),
                ("string_of_any", Open),
            ]),
            "{must}"
        );
    }
}

/// A part that is set again may be the one that was from there.
#[test]
fn a_part_that_is_set_again_leaves_no_yes() {
    assert_eq!(
        says("find call of untold::holds\nmust arg 1 from call of Home::path"),
        told([("a_part_set_again", Open), ("a_part_set_to_it", Holds)])
    );
}

/// `after` asks that the step ran, not how it ended: a `?` leaves behind what it asks, also where that step itself failed.
#[test]
fn a_question_mark_is_after_the_step_that_it_asks() {
    for (function, step, ways) in [
        ("itself_fails", "checked", 1),
        ("the_language_itself_fails", "fs::rename", 1),
        ("what_it_answers_fails", "checked", 2),
        ("a_later_one_fails", "checked", 1),
        ("a_lent_one_fails", "checked", 1),
        ("a_borrowed_one_fails", "checked", 1),
        ("a_replaced_one_fails", "checked", 1),
        ("one_through_a_borrow_fails", "checked", 1),
        ("one_in_a_list_fails", "checked", 1),
        ("one_put_in_a_list_fails", "checked", 1),
        ("one_in_some_fails", "checked", 1),
        ("in_an_argument", "checked", 1),
        ("through_an_argument", "checked", 1),
        ("in_its_own_field", "checked", 1),
        ("two_in_a_row", "checked", 2),
        ("each_in_a_loop", "checked", 1),
        ("a_field_fails", "in_a_struct", 1),
        ("a_part_fails", "in_a_tuple", 1),
        ("a_variant_fails", "in_an_enum", 1),
        ("a_none_behind_it", "checked", 1),
    ] {
        for (must, is) in [("must", Holds), ("must not maybe", Not)] {
            let check = format!(
                "find way out of {function}\nwhere by ?\n{must} after call of {step}"
            );
            assert_eq!(
                says(&check),
                vec![(function.to_owned(), is); ways],
                "{must}"
            );
        }
    }
}

/// On one of two ways another step fails, and the first was not asked.
#[test]
fn a_question_mark_behind_one_of_two_ways_is_not_after_the_step() {
    let check =
        "find way out of one_of_two_fails\nwhere by ?\nmust after call of checked";
    assert_eq!(says(check), told([("one_of_two_fails", Not)]));
}

/// Of functions that only call each other nothing tells who runs the first one.
#[test]
fn what_leads_to_a_round_is_not_known() {
    let ways = |function: &str| {
        says(&format!(
            "find call of later\nwhere in {function}\nmust after call of checked"
        ))
    };
    for (function, is) in [
        ("only_by_itself", Open),
        ("one_of_two", Open),
        ("in_a_round", Holds),
        ("again_behind", Holds),
        ("again_before", Not),
    ] {
        assert_eq!(ways(function), told([(function, is)]));
    }
}

#[test]
fn what_a_round_is_given_is_not_known() {
    for (function, is) in [
        ("value_by_itself", Open),
        ("value_again", Holds),
        ("value_then", Not),
    ] {
        let check = format!(
            "find call of take\nwhere in {function}\nmust arg 1 from call of Home::path"
        );
        assert_eq!(says(&check), told([(function, is)]));
    }
}

/// Whoever uses a static first runs what makes its value.
#[test]
fn what_a_static_runs_at_its_first_use_is_not_known() {
    for (function, every, never) in [
        ("first_by_closure", Open, Open),
        ("first_by_name", Open, Open),
        ("first_forced", Open, Open),
        ("first_local", Open, Open),
        ("first_local_cell", Open, Open),
        ("first_in_another", Open, Open),
        ("first_by_any", Open, Open),
        ("first_by_any_lazy", Open, Open),
        ("first_after", Not, Holds),
        ("first_behind_itself", Holds, Not),
    ] {
        for (must, is) in [("must", every), ("must not", never)] {
            let check = format!(
                "find call of later\nwhere in {function}\n{must} after call of first_use"
            );
            assert_eq!(says(&check), told([(function, is)]), "{must}");
        }
    }
    // One that is handed on nowhere.
    assert_eq!(
        says(
            "find call of later\nwhere in first_by_name\nmust not after call of unnamed::apart"
        ),
        told([("first_by_name", Holds)])
    );
}

/// Whoever is given a constant may run what lies in it.
#[test]
fn what_runs_out_of_a_constant_is_not_known() {
    for (function, every, never) in [
        ("by_a_lent_closure", Open, Open),
        ("by_a_kept_closure", Open, Open),
        ("by_a_lent_name", Open, Open),
        ("by_a_constant", Open, Open),
        ("through_one_that_runs_it", Open, Open),
        ("by_a_field", Open, Open),
        ("through_one_that_runs_a_list", Open, Open),
        ("by_a_whole_struct", Open, Open),
        ("by_any", Open, Open),
        ("plain", Not, Holds),
    ] {
        for (must, is) in [("must", every), ("must not", never)] {
            let check = format!(
                "find call of then\nwhere in {function}\n{must} after call of kept::step"
            );
            assert_eq!(says(&check), told([(function, is)]), "{must}");
        }
    }
}

/// A number and a text hold nothing that runs: what they are is told.
#[test]
fn a_plain_constant_is_known() {
    for at in [1, 2] {
        let check =
            format!("find call of kept::take\nmust arg {at} from call of Home::path");
        assert_eq!(says(&check), told([("plain", Not), ("plain", Not)]), "{at}");
    }
}

/// Each way in which a function runs that the code does not name there, one call further down.
#[test]
fn what_runs_without_its_name_is_not_known() {
    let says = |function: &str, must: &str, step: &str| {
        says(&format!(
            "find call of then\nwhere in {function}\n{must} after call of unnamed::{step}"
        ))
    };
    for function in [
        "by_field",
        "by_box",
        "by_counted",
        "by_list",
        "by_each",
        "by_option",
        "by_option_map",
        "by_array",
        "by_tuple",
        "by_enum",
        "by_map",
        "by_lock",
        "by_channel",
        "by_answer",
        "by_handed",
        "by_handed_list",
        "by_caught",
        "by_once",
        "by_thread",
        "by_lazy",
        "by_lazy_forced",
        "by_lazy_cell",
        "by_iterator",
        "by_iterator_consumed",
        "by_adapter",
        "by_any_type",
        "by_future",
        "by_trait",
        "by_drop",
        "by_scope",
        "by_cleared",
        "by_add",
        "by_any_add",
        "by_deref",
        "by_index",
        "by_equal",
        "by_contains",
        "by_shown",
        "by_next",
        "by_count",
        "by_any_next",
        "by_table",
        "by_static",
        "by_local",
        "by_type",
        "by_async_closure",
    ] {
        for must in ["must", "must not"] {
            let step = says(function, must, "step");
            assert_eq!(step, told([(function, Open)]), "{must}");
        }
        // The same function where nobody hands the step on.
        assert_eq!(says(function, "must", "apart"), told([(function, Not)]));
        assert_eq!(
            says(function, "must not", "apart"),
            told([(function, Holds)])
        );
    }
    // Nothing in it runs what it does not name.
    assert_eq!(says("by_plain", "must", "step"), told([("by_plain", Not)]));
    assert_eq!(
        says("by_plain", "must not", "step"),
        told([("by_plain", Holds)])
    );
}
