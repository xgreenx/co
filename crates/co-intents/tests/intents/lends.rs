//! What is read through a borrow by which something is changed.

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

static LENT: LazyLock<Vec<u8>> = LazyLock::new(|| written("lent", "lib"));

/// What is said of the places of `check` in the functions of one module, over the facts of `lent.rs`.
fn says(module: &str, check: &str) -> Vec<(String, Says)> {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("lent.flow"), &*LENT).expect("facts");
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let checks = Check::read(&format!("check it\n{check}")).expect("a check");
    let answer = checks[0].run(&Program::new(&facts)).expect("an answer");
    let places = answer.places.into_iter();
    let places = places
        .filter(|place| place.function.rsplit("::").nth(1) == Some(module))
        .collect();
    says_of(Answer { places, ..answer })
}

/// Break: read what lies behind a borrow as it was when that was made.
#[test]
fn a_read_through_a_borrow_sees_what_was_last_written() {
    assert_eq!(
        says(
            "lent",
            "find call of write\nmust arg path from call of lent::path"
        ),
        told([
            ("by_a_call", Open),
            ("by_a_write", Not),
            ("by_the_right_write", Holds),
            ("by_a_borrow_of_it", Open),
            ("by_a_write_to_a_borrow_of_it", Not),
            ("by_a_borrow_of_the_borrow", Open),
            ("by_another_place", Holds),
            ("by_another_place", Open),
            ("by_a_borrow_that_a_borrow_gave_another_place", Not),
            ("in_a_field", Open),
            ("written_in_a_field", Not),
            ("writes_it", Open),
            ("writes_of_a_pair", Open),
            ("writes_of_a_struct", Open),
            ("writes_of_perhaps", Open),
            ("writes_what_it_reads", Holds),
            ("by_a_look_at_the_borrow", Open),
            ("by_a_write_before_a_look_at_the_borrow", Not),
            ("by_a_look_at_a_look_at_the_borrow", Open),
            ("by_the_borrow_itself", Open),
            ("by_a_borrow_of_a_part", Not),
            ("by_a_borrow_that_was_given_another_place", Not),
            ("by_a_borrow_that_was_given_another_place", Open),
            ("only_looked_at", Holds),
            ("in_a_tuple", Open),
            ("only_lent", Holds),
            ("only_lent_in_a_field", Holds),
            ("changed_behind", Holds),
            ("changed_before", Holds),
        ])
    );
}

/// Break: file what is put somewhere through a borrow or a pointer under that alone.
#[test]
fn a_borrow_that_was_put_somewhere_changes_what_it_leads_to() {
    let all = says(
        "put",
        "find call of write\nmust arg path from call of lent::path",
    );
    let yes = all.iter().filter(|(_, says)| *says == Holds);
    let yes: Vec<_> = yes.map(|(function, _)| function.as_str()).collect();
    assert_eq!(
        (yes, all.len()),
        (
            vec!["and_read_before", "of_another", "by_shared_borrows"],
            20
        ),
        "{all:?}"
    );
}

/// Break: count no end of a life among what changes a value, or each of them.
#[test]
fn an_end_that_runs_code_changes_what_it_leads_to() {
    assert_eq!(
        says(
            "ends",
            "find call of write\nmust arg path from call of lent::path"
        ),
        told([
            ("of_a_guard", Open),
            ("of_a_guard_that_has_no_name", Open),
            ("of_a_guard_in_an_option", Open),
            ("of_a_guard_in_a_tuple", Open),
            ("of_a_guard_in_a_struct", Open),
            ("of_a_guard_in_a_vec", Open),
            ("of_a_guard_that_another_one_follows", Open),
            ("of_a_guard_beside_any_values", Open),
            ("of_a_boxed_guard", Open),
            ("of_a_guard_by_a_call", Open),
            ("of_a_guard_of_another", Holds),
            ("of_a_struct_that_runs_nothing", Holds),
            ("of_a_vec_that_runs_nothing", Holds),
        ])
    );
}

/// Break: the same for a function that runs later.
#[test]
fn a_function_that_was_put_somewhere_may_run() {
    assert_eq!(
        says("runs", "find call of act\nmust not after call of done"),
        told([
            ("a_function_in_a_vec", Open),
            ("a_closure_in_a_vec", Not),
            ("a_boxed_closure_in_a_vec", Open),
            ("a_closure_by_a_borrow", Open),
            ("a_function_by_a_borrow", Open),
            ("a_function_by_a_borrow", Open),
            ("a_function_by_a_call", Open),
            ("none_of_them", Holds),
        ])
    );
}
