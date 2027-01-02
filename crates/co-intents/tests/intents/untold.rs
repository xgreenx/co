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
        told([("a_part_set_again", Open), ("a_part_set_to_it", Open)])
    );
    assert_eq!(
        says("find call of untold::holds\nmust not arg 1 from call of Home::path"),
        told([("a_part_set_again", Open), ("a_part_set_to_it", Not)])
    );
}

/// What failed there may be a later step, where a function on the way may make a failure of its own. On one of two ways
/// another step fails, and the first was not asked.
#[test]
fn a_failure_is_the_steps_own_only_behind_known_functions() {
    let after = |function: &str, step: &str| {
        says(&format!(
            "find way out of {function}\nwhere an error\nmust after call of {step} gave Ok"
        ))
    };
    let ways = |function: &str| after(function, "checked");
    assert_eq!(
        after("the_language_itself_fails", "fs::rename"),
        told([("the_language_itself_fails", Not)])
    );
    assert_eq!(
        ways("what_it_answers_fails"),
        told([
            ("what_it_answers_fails", Not),
            ("what_it_answers_fails", Holds)
        ])
    );
    assert_eq!(ways("itself_fails"), told([("itself_fails", Not)]));
    assert_eq!(
        ways("a_later_one_fails"),
        told([("a_later_one_fails", Open)])
    );
    assert_eq!(ways("one_of_two_fails"), told([("one_of_two_fails", Not)]));
}

/// A value that is changed through a borrow, or comes out of something that held it, may be the step's own failure or not.
#[test]
fn a_failure_through_a_borrow_or_a_list_is_not_known() {
    for function in [
        "a_lent_one_fails",
        "a_borrowed_one_fails",
        "a_replaced_one_fails",
        "one_through_a_borrow_fails",
        "one_in_a_list_fails",
        "one_put_in_a_list_fails",
        "one_in_some_fails",
    ] {
        for must in ["must", "must not"] {
            let check = format!(
                "find way out of {function}\nwhere an error\n\
                 {must} after call of checked gave Ok"
            );
            assert_eq!(says(&check), told([(function, Open)]), "{must}");
        }
    }
}
