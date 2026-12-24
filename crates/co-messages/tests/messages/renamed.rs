//! What a company reads that calls each role otherwise.

use std::error::Error;

use co_core::company::Settings;
use co_fixtures::renamed::Renamed;
use co_store::called::called;

/// The suite runs these again as a program of the renamed company, where a role's key left in a sentence is no longer
/// the word they expect. Break: write `manager` in one of the sentences.
#[test]
fn each_sentence_names_a_role_as_the_company_does() -> Result<(), Box<dyn Error>> {
    match Settings::sample() {
        true => Renamed::open()?.passes(&[
            "held::a_developer_s_ask_is_refused",
            "notices::unheard_tells_each_sender_of_its_unread_messages",
            "question::a_question_passed_on_leaves_its_holder_and_carries_the_advice_to_the_manager",
            "received::a_header_and_a_question_name_a_role_as_the_company_does",
            "resolve::only_a_manager_adds_an_item_or_takes_one_off",
            "resolve::a_manager_alone_lets_lines_merge_by_themselves_and_any_member_ends_it",
            "resolve::only_a_manager_switches_the_gate_and_a_switch_that_changes_nothing_is_refused",
            "word::each_form_makes_its_sentence",
            "word::a_sentence_about_a_task_ends_no_hold",
            "word_mail::nobody_writes_to_the_owner_but_as_an_answer",
            "renamed::each_sentence_names_a_role_as_the_company_does",
        ])?,
        false => assert_eq!(called("manager").to_string(), "chef"),
    }
    Ok(())
}
