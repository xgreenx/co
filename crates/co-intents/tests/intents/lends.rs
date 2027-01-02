//! What is read through a borrow by which something is changed.

use super::{
    Says::{
        Holds,
        Not,
        Open,
    },
    says_of,
    told,
    written,
};
use co_intents::{
    Check,
    CrateFacts,
    Program,
};
use std::fs;
use tempfile::TempDir;

/// Break: read what lies behind a borrow as it was when that was made.
#[test]
fn a_read_through_a_borrow_sees_what_was_last_written() {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("lent.flow"), written("lent", "lib")).expect("facts");
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let check = "check it\nfind call of write\nmust arg path from call of lent::path";
    let checks = Check::read(check).expect("a check");
    let answer = checks[0].run(&Program::new(&facts)).expect("an answer");
    assert_eq!(
        says_of(answer),
        told([
            ("by_a_call", Open),
            ("by_a_write", Not),
            ("by_the_right_write", Holds),
            ("by_a_borrow_of_it", Open),
            ("by_a_write_to_a_borrow_of_it", Not),
            ("by_a_borrow_of_the_borrow", Open),
            ("by_another_place", Holds),
            ("by_another_place", Open),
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
