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
            "conflicts::the_author_of_a_request_on_the_owner_s_list_hears_what_its_new_head_needs",
            "duties::an_alert_that_starts_firing_tells_the_team_lead_once",
            "renamed::each_sentence_names_a_role_as_the_company_does",
            "runs::held::a_failed_run_quotes_its_alert_under_the_annotations",
            "selfmerge::a_line_whose_repository_merges_none_by_itself_is_told_once",
            "trunk::a_red_main_is_told_once_to_who_broke_it_and_the_lead_and_so_is_its_repair",
            "trunk::a_red_run_with_a_flaky_test_asks_its_author_for_the_other_alone",
            "weekly::a_late_run_is_told_once_and_covers_every_week_missed",
        ])?,
        false => assert_eq!(called("manager").to_string(), "chef"),
    }
    Ok(())
}
